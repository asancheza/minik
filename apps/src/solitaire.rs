//! Klondike draw-one; fixed piles, no heap, drag state or unbounded undo history.
use crate::game2048::Random;

pub const EMPTY: u8 = 52;
pub fn rank(card: u8) -> u8 {
    card % 13 + 1
}
pub fn suit(card: u8) -> usize {
    usize::from(card / 13)
}
pub fn red(card: u8) -> bool {
    matches!(suit(card), 1 | 2)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Waste,
    Foundation(usize),
    Column(usize, usize),
}

pub struct Board {
    // At most 13 descending face-up cards plus six hidden cards per column.
    pub columns: [[u8; 19]; 7],
    pub lengths: [u8; 7],
    pub hidden: [u8; 7],
    pub foundations: [u8; 4],
    pub selected: Option<Place>,
    pub moves: u32,
    stock: [u8; 24],
    stock_len: usize,
    waste: [u8; 24],
    waste_len: usize,
}
impl Board {
    pub fn new(random: &mut Random) -> Self {
        let mut deck = core::array::from_fn::<_, 52, _>(|i| i as u8);
        for i in (1..52).rev() {
            deck.swap(i, random.below(i + 1));
        }
        let mut b = Self {
            columns: [[EMPTY; 19]; 7],
            lengths: [0; 7],
            hidden: [0; 7],
            foundations: [0; 4],
            selected: None,
            moves: 0,
            stock: [EMPTY; 24],
            stock_len: 24,
            waste: [EMPTY; 24],
            waste_len: 0,
        };
        let mut n = 0;
        for col in 0..7 {
            b.lengths[col] = col as u8 + 1;
            b.hidden[col] = col as u8;
            for row in 0..=col {
                b.columns[col][row] = deck[n];
                n += 1;
            }
        }
        b.stock.copy_from_slice(&deck[28..]);
        b
    }
    pub fn won(&self) -> bool {
        self.foundations == [13; 4]
    }
    pub fn stock_count(&self) -> usize {
        self.stock_len
    }
    pub fn waste_top(&self) -> Option<u8> {
        self.waste_len.checked_sub(1).map(|i| self.waste[i])
    }
    pub fn draw(&mut self) -> bool {
        if self.won() {
            return false;
        }
        self.selected = None;
        if self.stock_len > 0 {
            self.stock_len -= 1;
            self.waste[self.waste_len] = self.stock[self.stock_len];
            self.waste_len += 1;
        } else if self.waste_len > 0 {
            for i in 0..self.waste_len {
                self.stock[i] = self.waste[self.waste_len - 1 - i];
            }
            self.stock_len = self.waste_len;
            self.waste_len = 0;
        } else {
            return false;
        }
        self.moves = self.moves.saturating_add(1);
        true
    }
    pub fn card(&self, at: Place) -> Option<u8> {
        match at {
            Place::Waste => self.waste_top(),
            Place::Foundation(i) if i < 4 && self.foundations[i] > 0 => {
                Some(i as u8 * 13 + self.foundations[i] - 1)
            }
            Place::Column(c, r)
                if c < 7
                    && r < usize::from(self.lengths[c])
                    && r >= usize::from(self.hidden[c]) =>
            {
                Some(self.columns[c][r])
            }
            _ => None,
        }
    }
    fn sequence_len(&self, from: Place) -> Option<usize> {
        self.card(from)?;
        if let Place::Column(c, r) = from {
            let len = usize::from(self.lengths[c]);
            for row in r + 1..len {
                let (a, b) = (self.columns[c][row - 1], self.columns[c][row]);
                if rank(a) != rank(b) + 1 || red(a) == red(b) {
                    return None;
                }
            }
            Some(len - r)
        } else {
            Some(1)
        }
    }
    pub fn legal(&self, from: Place, to: Place) -> bool {
        let Some(card) = self.card(from) else {
            return false;
        };
        let Some(count) = self.sequence_len(from) else {
            return false;
        };
        match to {
            Place::Foundation(i) => {
                i < 4 && count == 1 && suit(card) == i && rank(card) == self.foundations[i] + 1
            }
            Place::Column(c, _) if c < 7 => {
                if matches!(from,Place::Column(src,_) if src == c)
                    || usize::from(self.lengths[c]) + count > self.columns[c].len()
                {
                    return false;
                }
                if self.lengths[c] == 0 {
                    rank(card) == 13
                } else {
                    let top = self.columns[c][usize::from(self.lengths[c]) - 1];
                    rank(top) == rank(card) + 1 && red(top) != red(card)
                }
            }
            _ => false,
        }
    }
    pub fn play(&mut self, from: Place, to: Place) -> bool {
        if self.won() || !self.legal(from, to) {
            return false;
        }
        let count = self.sequence_len(from).unwrap();
        let card = self.card(from).unwrap();
        match to {
            Place::Foundation(i) => self.foundations[i] += 1,
            Place::Column(c, _) => {
                let start = usize::from(self.lengths[c]);
                for i in 0..count {
                    self.columns[c][start + i] = if let Place::Column(src, r) = from {
                        self.columns[src][r + i]
                    } else {
                        card
                    };
                }
                self.lengths[c] += count as u8;
            }
            _ => unreachable!(),
        }
        match from {
            Place::Waste => self.waste_len -= 1,
            Place::Foundation(i) => self.foundations[i] -= 1,
            Place::Column(c, _) => {
                self.lengths[c] -= count as u8;
                if self.hidden[c] > 0 && self.lengths[c] == self.hidden[c] {
                    self.hidden[c] -= 1;
                }
            }
        }
        self.selected = None;
        self.moves = self.moves.saturating_add(1);
        true
    }
    pub fn select(&mut self, at: Place) -> &'static str {
        if self.won() {
            return "";
        }
        if let Some(from) = self.selected {
            if self.play(from, at) {
                return "";
            }
            if from == at {
                self.selected = None;
                return "";
            }
        }
        if self.sequence_len(at).is_some() {
            self.selected = Some(at);
            "Choose a column or foundation"
        } else {
            "Illegal destination"
        }
    }
    pub fn to_foundation(&mut self, from: Place) -> bool {
        self.card(from)
            .is_some_and(|card| self.play(from, Place::Foundation(suit(card))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn empty() -> Board {
        let mut b = Board::new(&mut Random::new(1));
        b.lengths = [0; 7];
        b.hidden = [0; 7];
        b.stock_len = 0;
        b.waste_len = 0;
        b
    }
    #[test]
    fn deal_unique_draw_one_recycle_order_and_no_card_loss() {
        let mut b = Board::new(&mut Random::new(42));
        let mut seen = [false; 52];
        for c in 0..7 {
            assert_eq!(b.lengths[c], c as u8 + 1);
            assert_eq!(b.hidden[c], c as u8);
            for r in 0..=c {
                let card = b.columns[c][r] as usize;
                assert!(!seen[card]);
                seen[card] = true;
            }
        }
        let mut order = [0; 24];
        for card in &mut order {
            assert!(b.draw());
            *card = b.waste_top().unwrap();
            assert!(!seen[*card as usize]);
            seen[*card as usize] = true;
        }
        assert!(seen.iter().all(|v| *v));
        assert_eq!(b.stock_count(), 0);
        assert!(b.draw());
        assert_eq!(b.stock_count(), 24);
        assert_eq!(b.waste_top(), None);
        for card in order {
            assert!(b.draw());
            assert_eq!(b.waste_top(), Some(card));
        }
    }
    #[test]
    fn descending_alternating_sequences_king_only_empty_and_uncover() {
        let mut b = empty();
        b.columns[0][0] = 8;
        b.columns[0][1] = 20;
        b.columns[0][2] = 6;
        b.lengths[0] = 3;
        b.hidden[0] = 1;
        b.columns[1][0] = 8;
        b.lengths[1] = 1;
        assert!(!b.play(Place::Column(0, 0), Place::Column(1, 0)));
        assert!(!b.play(Place::Column(0, 1), Place::Column(2, 0)));
        assert!(b.play(Place::Column(0, 1), Place::Column(1, 0)));
        assert_eq!(b.lengths[1], 3);
        assert_eq!(b.hidden[0], 0);
        assert_eq!(&b.columns[1][..3], &[8, 20, 6]);
        b.columns[2][0] = 12;
        b.lengths[2] = 1;
        assert!(b.play(Place::Column(2, 0), Place::Column(3, 0)));
        b.columns[4][0] = 7;
        b.lengths[4] = 1;
        assert!(!b.play(Place::Column(4, 0), Place::Column(0, 0)));
    }
    #[test]
    fn foundations_single_suit_ascending_back_to_tableau_and_win() {
        let mut b = empty();
        b.waste[0] = 13;
        b.waste_len = 1;
        assert!(!b.play(Place::Waste, Place::Foundation(0)));
        assert!(b.to_foundation(Place::Waste));
        assert_eq!(b.foundations[1], 1);
        b.columns[0][0] = 1;
        b.lengths[0] = 1;
        assert!(b.play(Place::Foundation(1), Place::Column(0, 0)));
        assert_eq!(b.foundations[1], 0);
        assert!(b.to_foundation(Place::Column(0, 1)));
        b.foundations = [13, 13, 13, 12];
        b.waste[0] = 51;
        b.waste_len = 1;
        assert!(b.to_foundation(Place::Waste));
        assert!(b.won());
        assert!(!b.draw());
    }
    #[test]
    fn legal_play_and_redeals_keep_every_card_exactly_once() {
        fn inventory(b: &Board) {
            let mut counts = [0u8; 52];
            for c in 0..7 {
                for card in &b.columns[c][..usize::from(b.lengths[c])] {
                    counts[usize::from(*card)] += 1;
                }
            }
            for card in b.stock[..b.stock_len]
                .iter()
                .chain(b.waste[..b.waste_len].iter())
            {
                counts[usize::from(*card)] += 1;
            }
            for s in 0..4 {
                for rank in 0..b.foundations[s] {
                    counts[s * 13 + usize::from(rank)] += 1;
                }
            }
            assert!(counts.iter().all(|count| *count == 1));
        }
        for seed in 0..4 {
            let mut random = Random::new(seed);
            let mut b = Board::new(&mut random);
            for _ in 0..300 {
                inventory(&b);
                let source = match random.below(12) {
                    0 => Place::Waste,
                    1..=4 => Place::Foundation(random.below(4)),
                    _ => {
                        let c = random.below(7);
                        Place::Column(c, random.below(usize::from(b.lengths[c]).max(1)))
                    }
                };
                let mut moved = false;
                for i in 0..11 {
                    let to = if i < 4 {
                        Place::Foundation(i)
                    } else {
                        Place::Column(i - 4, 0)
                    };
                    if b.play(source, to) {
                        moved = true;
                        break;
                    }
                }
                if !moved {
                    b.draw();
                }
            }
            inventory(&b);
        }
    }
}
