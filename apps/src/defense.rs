//! Rampart Vale: original fixed-capacity archer defense with a native 2.5D view.
use crate::{
    graphical_games::{number_size, rect, text_fit, Painter, ACCENT, INK},
    wm::Rect,
};

pub const WIDTH: usize = 10;
pub const HEIGHT: usize = 8;
pub const COST: u16 = 30;
pub const WAVES: u8 = 3;
pub const MAX_TOWERS: usize = 6;
pub const MAX_ENEMIES: usize = 8;
pub const MAX_ARROWS: usize = 24;
const UNIT: i32 = 256;
const ROAD: [(usize, usize); 12] = [
    (0, 3),
    (1, 3),
    (2, 3),
    (3, 3),
    (3, 4),
    (4, 4),
    (5, 4),
    (6, 4),
    (6, 3),
    (7, 3),
    (8, 3),
    (9, 3),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Ready,
    Playing,
    Won,
    Lost,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildError {
    InvalidCell,
    Road,
    Rock,
    Occupied,
    NoGold,
    Full,
    Finished,
}
#[derive(Clone, Copy)]
pub struct Tower {
    pub cell: usize,
    cooldown: u8,
}
#[derive(Clone, Copy)]
pub struct Enemy {
    pub active: bool,
    pub progress: u16,
    pub hp: u8,
    pub max_hp: u8,
    serial: u16,
}
impl Enemy {
    const EMPTY: Self = Self {
        active: false,
        progress: 0,
        hp: 0,
        max_hp: 0,
        serial: 0,
    };
    pub fn position(&self) -> (i32, i32) {
        let at = usize::from(self.progress) / UNIT as usize;
        let at = at.min(ROAD.len() - 1);
        let next = (at + 1).min(ROAD.len() - 1);
        let fraction = i32::from(self.progress) % UNIT;
        let (x, y) = ROAD[at];
        let (nx, ny) = ROAD[next];
        (
            x as i32 * UNIT + UNIT / 2 + (nx as i32 - x as i32) * fraction,
            y as i32 * UNIT + UNIT / 2 + (ny as i32 - y as i32) * fraction,
        )
    }
}
#[derive(Clone, Copy)]
pub struct Arrow {
    pub active: bool,
    pub x: i32,
    pub y: i32,
    target: usize,
    serial: u16,
}
impl Arrow {
    const EMPTY: Self = Self {
        active: false,
        x: 0,
        y: 0,
        target: 0,
        serial: 0,
    };
}

pub struct Board {
    pub towers: [Option<Tower>; MAX_TOWERS],
    pub enemies: [Enemy; MAX_ENEMIES],
    pub arrows: [Arrow; MAX_ARROWS],
    pub gold: u16,
    pub health: u8,
    pub wave: u8,
    pub spawned: u8,
    pub kills: u16,
    pub score: u64,
    pub shots: u64,
    pub state: State,
    spawn_delay: u8,
    serial: u16,
}
impl Default for Board {
    fn default() -> Self {
        Self {
            towers: [None; MAX_TOWERS],
            enemies: [Enemy::EMPTY; MAX_ENEMIES],
            arrows: [Arrow::EMPTY; MAX_ARROWS],
            gold: 90,
            health: 100,
            wave: 0,
            spawned: 0,
            kills: 0,
            score: 0,
            shots: 0,
            state: State::Ready,
            spawn_delay: 0,
            serial: 0,
        }
    }
}
pub fn road(cell: usize) -> bool {
    ROAD.contains(&(cell % WIDTH, cell / WIDTH))
}
fn rock(cell: usize) -> bool {
    [0, 1, 70, 79].contains(&cell)
}
impl Board {
    pub fn place(&mut self, cell: usize) -> Result<(), BuildError> {
        if matches!(self.state, State::Won | State::Lost) {
            return Err(BuildError::Finished);
        }
        if cell >= WIDTH * HEIGHT {
            return Err(BuildError::InvalidCell);
        }
        if road(cell) {
            return Err(BuildError::Road);
        }
        if rock(cell) {
            return Err(BuildError::Rock);
        }
        if self.towers.iter().flatten().any(|tower| tower.cell == cell) {
            return Err(BuildError::Occupied);
        }
        if self.gold < COST {
            return Err(BuildError::NoGold);
        }
        let Some(slot) = self.towers.iter_mut().find(|tower| tower.is_none()) else {
            return Err(BuildError::Full);
        };
        *slot = Some(Tower { cell, cooldown: 0 });
        self.gold -= COST;
        Ok(())
    }
    pub fn begin(&mut self) -> bool {
        if self.state != State::Ready {
            return false;
        }
        self.state = State::Playing;
        self.wave = 1;
        true
    }
    pub fn tick(&mut self) -> bool {
        if self.state != State::Playing {
            return false;
        }
        let count = 2 + self.wave * 2;
        if self.spawn_delay > 0 {
            self.spawn_delay -= 1;
        } else if self.spawned < count {
            self.serial += 1;
            let hp = 6 + self.wave * 3;
            self.enemies[usize::from(self.spawned)] = Enemy {
                active: true,
                progress: 0,
                hp,
                max_hp: hp,
                serial: self.serial,
            };
            self.spawned += 1;
            self.spawn_delay = 12;
        }
        for enemy in &mut self.enemies {
            if !enemy.active {
                continue;
            }
            enemy.progress += 32;
            if usize::from(enemy.progress) >= (ROAD.len() - 1) * UNIT as usize {
                enemy.active = false;
                self.health = self.health.saturating_sub(10);
            }
        }
        if self.health == 0 {
            self.state = State::Lost;
            self.arrows.fill(Arrow::EMPTY);
            return true;
        }
        for arrow in &mut self.arrows {
            if !arrow.active {
                continue;
            }
            let enemy = &mut self.enemies[arrow.target];
            if !enemy.active || enemy.serial != arrow.serial {
                arrow.active = false;
                continue;
            }
            let (x, y) = enemy.position();
            let (dx, dy) = (x - arrow.x, y - arrow.y);
            let distance = dx.abs().max(dy.abs());
            if distance <= 128 {
                arrow.active = false;
                if enemy.hp <= 4 {
                    enemy.active = false;
                    enemy.hp = 0;
                    self.gold += 10;
                    self.kills += 1;
                    self.score += 100;
                } else {
                    enemy.hp -= 4;
                }
            } else {
                arrow.x += dx * 128 / distance;
                arrow.y += dy * 128 / distance;
            }
        }
        for tower in self.towers.iter_mut().flatten() {
            if tower.cooldown > 0 {
                tower.cooldown -= 1;
                continue;
            }
            let x = (tower.cell % WIDTH) as i32 * UNIT + UNIT / 2;
            let y = (tower.cell / WIDTH) as i32 * UNIT + UNIT / 2;
            let target = self
                .enemies
                .iter()
                .enumerate()
                .filter(|(_, enemy)| {
                    let (ex, ey) = enemy.position();
                    enemy.active && (ex - x).pow(2) + (ey - y).pow(2) <= (3 * UNIT).pow(2)
                })
                .max_by_key(|(_, enemy)| enemy.progress);
            if let Some((target, enemy)) = target {
                if let Some(arrow) = self.arrows.iter_mut().find(|arrow| !arrow.active) {
                    *arrow = Arrow {
                        active: true,
                        x,
                        y,
                        target,
                        serial: enemy.serial,
                    };
                    self.shots += 1;
                    tower.cooldown = 8;
                }
            }
        }
        if self.spawned == count && self.enemies.iter().all(|enemy| !enemy.active) {
            self.arrows.fill(Arrow::EMPTY);
            if self.wave == WAVES {
                self.state = State::Won;
            } else {
                self.wave += 1;
                self.spawned = 0;
                self.spawn_delay = 30;
                self.enemies.fill(Enemy::EMPTY);
            }
        }
        true
    }
}

pub fn screen(map: Rect, cell: i32, x: i32, y: i32) -> (i32, i32) {
    (
        map.x + HEIGHT as i32 * cell + (x - y) * cell / UNIT,
        map.y + 36 + (x + y - UNIT) * cell / (UNIT * 2),
    )
}
pub fn hit(map: Rect, cell: i32, x: i32, y: i32) -> Option<usize> {
    if !map.contains(x, y) {
        return None;
    }
    let dx = x - map.x - HEIGHT as i32 * cell;
    let dy = y - map.y - 36;
    let wx = (dx * UNIT / cell + dy * UNIT * 2 / cell + UNIT).div_euclid(2);
    let wy = (-dx * UNIT / cell + dy * UNIT * 2 / cell + UNIT).div_euclid(2);
    if wx < 0 || wy < 0 || wx >= WIDTH as i32 * UNIT || wy >= HEIGHT as i32 * UNIT {
        return None;
    }
    Some((wy / UNIT) as usize * WIDTH + (wx / UNIT) as usize)
}
fn diamond(p: &mut impl Painter, x: i32, y: i32, w: i32, h: i32, color: u32) {
    if let Some(line) = p.scanline() {
        let band = line - y;
        if band.abs() <= h {
            let half = w * (h - band.abs()) / h.max(1);
            p.fill(rect(x - half, line, half * 2 + 1, 1), color);
        }
        return;
    }
    for band in -h..=h {
        let half = w * (h - band.abs()) / h.max(1);
        p.fill(rect(x - half, y + band, half * 2 + 1, 1), color);
    }
}
fn block(p: &mut impl Painter, x: i32, y: i32, w: i32, h: i32, height: i32, color: u32) {
    p.fill(rect(x - w, y - height, w, height), color);
    p.fill(rect(x, y - height, w + 1, height), (color & 0xfefefe) >> 1);
    diamond(p, x, y, w, h, (color & 0xfefefe) >> 1);
    diamond(p, x, y - height, w, h, 0xd4d5b3);
}
fn city(p: &mut impl Painter, x: i32, y: i32) {
    block(p, x, y, 24, 12, 38, 0xc3baa3);
    for offset in [-20, 20] {
        block(p, x + offset, y - 8, 11, 6, 52, 0xccc4b0);
        diamond(p, x + offset, y - 60, 12, 7, 0xb56956);
        p.fill(rect(x + offset, y - 80, 1, 20), INK);
        p.fill(rect(x + offset + 1, y - 80, 10, 6), ACCENT);
    }
    p.fill(rect(x - 5, y - 20, 10, 20), 0x383c42);
    for offset in [-16, 0, 16] {
        p.fill(rect(x + offset - 3, y - 44, 7, 8), 0xe8dfc8);
    }
}
impl Board {
    pub fn draw(
        &self,
        p: &mut impl Painter,
        r: Rect,
        map: Rect,
        cell: i32,
        cursor: usize,
        paused: bool,
        notice: &str,
    ) {
        for (i, (label, value)) in [
            ("Gold", u64::from(self.gold)),
            ("City", u64::from(self.health)),
            ("Wave", u64::from(self.wave)),
            ("Score", self.score),
        ]
        .into_iter()
        .enumerate()
        {
            let x = r.x + 8 + i as i32 * (r.w - 16) / 4;
            let size = if r.w < 440 { 8 } else { 12 };
            p.text(x, r.y + 40, label, INK, size);
            number_size(
                p,
                x + if size == 8 { 28 } else { 44 },
                r.y + 40,
                value,
                size,
            );
        }
        for depth in 0..WIDTH + HEIGHT - 1 {
            for x in 0..WIDTH {
                if depth < x || depth - x >= HEIGHT {
                    continue;
                }
                let y = depth - x;
                let index = y * WIDTH + x;
                let (sx, sy) = screen(
                    map,
                    cell,
                    x as i32 * UNIT + UNIT / 2,
                    y as i32 * UNIT + UNIT / 2,
                );
                diamond(p, sx, sy + 4, cell, cell / 2, 0x294b43);
                diamond(
                    p,
                    sx,
                    sy,
                    cell - 1,
                    cell / 2 - 1,
                    if road(index) {
                        0xb29976
                    } else if cursor == index {
                        ACCENT
                    } else if (x + y) % 2 == 0 {
                        0x477762
                    } else {
                        0x3d6958
                    },
                );
            }
        }
        for depth in 0..WIDTH + HEIGHT - 1 {
            for x in 0..WIDTH {
                if depth < x || depth - x >= HEIGHT {
                    continue;
                }
                let y = depth - x;
                let index = y * WIDTH + x;
                let (sx, sy) = screen(
                    map,
                    cell,
                    x as i32 * UNIT + UNIT / 2,
                    y as i32 * UNIT + UNIT / 2,
                );
                if index == 39 {
                    city(p, sx, sy);
                } else if rock(index) {
                    block(p, sx, sy, 9, 5, 9, 0x858c86);
                }
                if self
                    .towers
                    .iter()
                    .flatten()
                    .any(|tower| tower.cell == index)
                {
                    block(p, sx, sy, 10, 5, 28, 0xba8652);
                    diamond(p, sx, sy - 28, 14, 7, 0xdeb985);
                    p.fill(rect(sx - 2, sy - 39, 5, 11), 0x38685b);
                    p.fill(rect(sx - 3, sy - 44, 6, 5), 0xf7cba0);
                    p.fill(rect(sx + 5, sy - 40, 2, 9), 0xe3c289);
                }
            }
            if paused {
                continue;
            }
            for enemy in self.enemies.iter().filter(|enemy| enemy.active) {
                let (x, y) = enemy.position();
                if (x / UNIT + y / UNIT) as usize != depth {
                    continue;
                }
                let (sx, sy) = screen(map, cell, x, y);
                diamond(p, sx, sy + 2, 7, 3, 0x263e36);
                p.fill(rect(sx - 3, sy - 12, 7, 10), 0xb5515a);
                p.fill(rect(sx - 2, sy - 17, 5, 5), 0xf4c599);
                p.fill(rect(sx - 4, sy - 20, 9, 4), 0x8d3646);
                p.fill(rect(sx - 3, sy - 2, 2, 4), 0x263449);
                p.fill(rect(sx + 2, sy - 2, 2, 4), 0x263449);
                p.fill(rect(sx - 8, sy - 25, 16, 2), 0x263449);
                p.fill(
                    rect(
                        sx - 8,
                        sy - 25,
                        i32::from(enemy.hp) * 16 / i32::from(enemy.max_hp),
                        2,
                    ),
                    0xef9570,
                );
            }
            for arrow in self.arrows.iter().filter(|arrow| arrow.active && !paused) {
                if (arrow.x / UNIT + arrow.y / UNIT) as usize != depth {
                    continue;
                }
                let (sx, sy) = screen(map, cell, arrow.x, arrow.y);
                p.fill(rect(sx - 2, sy - 16, 5, 2), 0xffe7ac);
                p.fill(rect(sx + 2, sy - 17, 2, 4), INK);
            }
        }
        let controls = map.y + map.h + 8;
        p.fill(rect(map.x, controls, 140, 24), 0x35405a);
        p.text(
            map.x + 6,
            controls + 3,
            if self.state == State::Ready {
                "Space: waves"
            } else {
                "3 waves"
            },
            ACCENT,
            12,
        );
        text_fit(
            p,
            rect(map.x + 152, controls + 3, r.x + r.w - 8 - map.x - 152, 16),
            "Grass: build (30)",
            ACCENT,
            12,
        );
        text_fit(
            p,
            rect(r.x + 8, controls + 30, r.w - 16, 16),
            if notice.is_empty() {
                "Arrows + Enter: build / P: pause / R: reset"
            } else {
                notice
            },
            INK,
            12,
        );
        if paused {
            p.text(map.x, controls + 50, "Defense paused", INK, 12);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placement_costs_bounds_roads_and_capacity() {
        let mut b = Board::default();
        assert_eq!(b.place(80), Err(BuildError::InvalidCell));
        assert_eq!(b.place(33), Err(BuildError::Road));
        assert_eq!(b.place(0), Err(BuildError::Rock));
        b.place(23).unwrap();
        assert_eq!(b.gold, 60);
        assert_eq!(b.place(23), Err(BuildError::Occupied));
        b.place(35).unwrap();
        b.place(47).unwrap();
        assert_eq!(b.place(24), Err(BuildError::NoGold));
        b.gold = 300;
        for cell in [24, 25, 26] {
            b.place(cell).unwrap();
        }
        assert_eq!(b.place(27), Err(BuildError::Full));
    }
    #[test]
    fn arrows_reward_once_waves_win_and_undefended_city_loses() {
        let mut b = Board::default();
        for cell in [23, 35, 47] {
            b.place(cell).unwrap();
        }
        assert!(!b.tick());
        assert!(b.begin());
        assert!(!b.begin());
        for _ in 0..3000 {
            b.tick();
            if b.state != State::Playing {
                break;
            }
        }
        assert_eq!(b.state, State::Won);
        assert_eq!(b.kills, 18);
        assert_eq!(b.score, 1800);
        assert_eq!(b.gold, 180);
        assert!(b.shots > u64::from(b.kills));
        assert_eq!(b.health, 100);
        assert!(!b.tick());
        assert_eq!(b.place(24), Err(BuildError::Finished));
        let mut b = Board::default();
        b.begin();
        for _ in 0..3000 {
            b.tick();
        }
        assert_eq!(b.state, State::Lost);
        assert_eq!(b.health, 0);
        assert_eq!(b.kills, 0);
        b = Board::default();
        assert_eq!(b.state, State::Ready);
        assert_eq!(b.gold, 90);
        assert!(b.towers.iter().all(Option::is_none));
    }
    #[test]
    fn scanline_diamonds_match_full_raster_at_both_scales_and_edges() {
        struct Raster {
            scale: i32,
            row: Option<i32>,
            pixels: [u32; 80 * 64],
        }
        impl Painter for Raster {
            fn fill(&mut self, r: Rect, color: u32) {
                for y in (r.y * self.scale).max(0)..((r.y + r.h) * self.scale).min(32 * self.scale)
                {
                    if self.row.is_some_and(|row| row != y) {
                        continue;
                    }
                    for x in
                        (r.x * self.scale).max(0)..((r.x + r.w) * self.scale).min(40 * self.scale)
                    {
                        self.pixels[(y * 80 + x) as usize] = color;
                    }
                }
            }
            fn text(&mut self, _: i32, _: i32, _: &str, _: u32, _: u16) {}
            fn scanline(&self) -> Option<i32> {
                self.row.map(|row| row / self.scale)
            }
        }
        let shapes = [
            (20, 16, 13, 7),
            (2, 2, 10, 5),
            (-4, 29, 8, 4),
            (39, 31, 14, 8),
            (20, 10, 0, 0),
        ];
        for scale in [1, 2] {
            let mut full = Raster {
                scale,
                row: None,
                pixels: [0; 80 * 64],
            };
            let mut rows = Raster {
                scale,
                row: None,
                pixels: [0; 80 * 64],
            };
            for (index, (x, y, w, h)) in shapes.into_iter().enumerate() {
                diamond(&mut full, x, y, w, h, index as u32 + 1);
            }
            for row in 0..32 * scale {
                rows.row = Some(row);
                for (index, (x, y, w, h)) in shapes.into_iter().enumerate() {
                    diamond(&mut rows, x, y, w, h, index as u32 + 1);
                }
            }
            assert_eq!(full.pixels, rows.pixels);
        }
    }
    #[test]
    fn isometric_hitboxes_round_trip_both_sizes_and_reject_edges() {
        for cell in [20, 28] {
            let map = rect(8, 64, cell * 18, cell * 9 + 48);
            for index in 0..WIDTH * HEIGHT {
                let (x, y) = screen(
                    map,
                    cell,
                    (index % WIDTH) as i32 * UNIT + UNIT / 2,
                    (index / WIDTH) as i32 * UNIT + UNIT / 2,
                );
                assert_eq!(hit(map, cell, x, y), Some(index));
            }
            assert_eq!(hit(map, cell, map.x - 1, map.y), None);
            assert_eq!(hit(map, cell, map.x, map.y), None);
        }
    }
}
