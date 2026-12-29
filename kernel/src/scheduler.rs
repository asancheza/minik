//! Bounded weighted round-robin service with an oldest-ready aging escape.

pub const AGING_US: u64 = 100_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Class {
    #[default]
    Normal,
    Interactive,
    Background,
}

impl Class {
    pub fn from_u64(value: u64) -> Option<Self> {
        match value {
            0 => Some(Self::Normal),
            1 => Some(Self::Interactive),
            2 => Some(Self::Background),
            _ => None,
        }
    }

    pub fn donate(classes: &mut [Class], blockers: &[u32]) {
        assert_eq!(classes.len(), blockers.len());
        assert!(classes.len() <= 32);
        for _ in 0..classes.len() {
            let mut changed = false;
            for waiter in 0..classes.len() {
                for holder in 0..classes.len() {
                    if blockers[waiter] & (1 << holder) != 0 {
                        let inherited = classes[holder].inherit(classes[waiter]);
                        changed |= inherited != classes[holder];
                        classes[holder] = inherited;
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }

    pub fn value(self) -> u64 {
        match self {
            Self::Normal => 0,
            Self::Interactive => 1,
            Self::Background => 2,
        }
    }

    pub fn inherit(self, waiter: Self) -> Self {
        match (self, waiter) {
            (Self::Interactive, _) | (_, Self::Interactive) => Self::Interactive,
            (Self::Normal, _) | (_, Self::Normal) => Self::Normal,
            _ => Self::Background,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Latency {
    pub count: u64,
    pub total_us: u64,
    pub max_us: u64,
}

impl Latency {
    pub fn record(&mut self, elapsed: u64) {
        self.count = self.count.saturating_add(1);
        self.total_us = self.total_us.saturating_add(elapsed);
        self.max_us = self.max_us.max(elapsed);
    }
}

#[derive(Clone, Copy)]
pub struct TaskState {
    pub class: Class,
    pub ready_since: Option<u64>,
    pub syscall_since: Option<u64>,
    blocked_since: Option<u64>,
    pub runnable: Latency,
    pub syscall: Latency,
    pub head_of_line_us: u64,
}

impl TaskState {
    pub const NEW: Self = Self {
        class: Class::Normal,
        ready_since: None,
        syscall_since: None,
        blocked_since: None,
        runnable: Latency {
            count: 0,
            total_us: 0,
            max_us: 0,
        },
        syscall: Latency {
            count: 0,
            total_us: 0,
            max_us: 0,
        },
        head_of_line_us: 0,
    };

    pub fn eligible(&mut self, now: u64, ready: bool, head_of_line: bool) {
        if ready {
            self.ready_since.get_or_insert(now);
        } else {
            self.ready_since = None;
        }
        if head_of_line {
            self.blocked_since.get_or_insert(now);
        } else if let Some(start) = self.blocked_since.take() {
            self.head_of_line_us = self
                .head_of_line_us
                .saturating_add(now.saturating_sub(start));
        }
    }

    pub fn served(&mut self, now: u64) -> u64 {
        let elapsed = self
            .ready_since
            .take()
            .map_or(0, |start| now.saturating_sub(start));
        self.runnable.record(elapsed);
        elapsed
    }

    pub fn completed(&mut self, now: u64) {
        if let Some(start) = self.syscall_since.take() {
            self.syscall.record(now.saturating_sub(start));
        }
    }

    pub fn head_of_line(&self, now: u64) -> u64 {
        self.head_of_line_us.saturating_add(
            self.blocked_since
                .map_or(0, |start| now.saturating_sub(start)),
        )
    }
}

#[derive(Clone, Copy)]
pub struct Candidate {
    pub class: Class,
    pub since: u64,
}

const TURNS: [Class; 7] = [
    Class::Interactive,
    Class::Interactive,
    Class::Normal,
    Class::Interactive,
    Class::Normal,
    Class::Interactive,
    Class::Background,
];

#[derive(Clone, Copy)]
pub struct Policy {
    turn: usize,
}

impl Policy {
    pub const NEW: Self = Self { turn: 0 };

    pub fn choose(
        &mut self,
        candidates: &[Option<Candidate>],
        cursor: usize,
        now: u64,
    ) -> Option<usize> {
        let order = (1..=candidates.len()).map(|offset| (cursor + offset) % candidates.len());
        let aged = order
            .clone()
            .filter_map(|index| {
                let candidate = candidates[index]?;
                (now.saturating_sub(candidate.since) >= AGING_US)
                    .then_some((index, candidate.since))
            })
            .min_by_key(|&(_, since)| since);
        if let Some((index, _)) = aged {
            return Some(index);
        }
        for offset in 0..TURNS.len() {
            let turn = (self.turn + offset) % TURNS.len();
            if let Some(index) = order.clone().find(|&index| {
                candidates[index].is_some_and(|candidate| candidate.class == TURNS[turn])
            }) {
                self.turn = (turn + 1) % TURNS.len();
                return Some(index);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturated_classes_receive_four_two_one_service() {
        let mut policy = Policy::NEW;
        let candidates = [Class::Normal, Class::Interactive, Class::Background]
            .map(|class| Some(Candidate { class, since: 0 }));
        let mut counts = [0; 3];
        let mut cursor = 2;
        for _ in 0..700 {
            cursor = policy.choose(&candidates, cursor, 0).unwrap();
            counts[cursor] += 1;
        }
        assert_eq!(counts, [200, 400, 100]);
    }

    #[test]
    fn aging_services_oldest_then_rotates_ties() {
        let mut policy = Policy::NEW;
        let mut candidates = [
            Some(Candidate {
                class: Class::Interactive,
                since: 50,
            }),
            Some(Candidate {
                class: Class::Background,
                since: 0,
            }),
            Some(Candidate {
                class: Class::Normal,
                since: 0,
            }),
        ];
        assert_eq!(policy.choose(&candidates, 0, AGING_US), Some(1));
        candidates[1].as_mut().unwrap().since = AGING_US;
        assert_eq!(policy.choose(&candidates, 1, AGING_US), Some(2));
        candidates[1].as_mut().unwrap().since = 0;
        assert_eq!(policy.choose(&candidates, 1, AGING_US), Some(2));
    }

    #[test]
    fn single_class_rotates_and_ineligible_tasks_cannot_age_in() {
        let mut policy = Policy::NEW;
        let candidates = [
            None,
            Some(Candidate {
                class: Class::Normal,
                since: 0,
            }),
            Some(Candidate {
                class: Class::Normal,
                since: 0,
            }),
        ];
        assert_eq!(policy.choose(&candidates, 0, 0), Some(1));
        assert_eq!(policy.choose(&candidates, 1, 0), Some(2));
        assert_eq!(policy.choose(&[None; 3], 0, u64::MAX), None);
        assert_eq!(policy.choose(&[], 0, 0), None);
    }

    #[test]
    fn blocked_time_is_not_runnable_or_cpu_time() {
        let mut state = TaskState::NEW;
        state.syscall_since = Some(5);
        state.eligible(10, false, true);
        state.eligible(500, false, true);
        state.eligible(1_000, true, false);
        assert_eq!(state.served(1_025), 25);
        state.completed(1_030);
        assert_eq!(state.head_of_line_us, 990);
        assert_eq!(state.runnable.total_us, 25);
        assert_eq!(state.syscall.total_us, 1_025);
        state.completed(1_100);
        assert_eq!(state.syscall.count, 1);
    }

    #[test]
    fn donation_is_transitive_without_changing_configured_class() {
        assert_eq!(
            Class::Background.inherit(Class::Interactive),
            Class::Interactive
        );
        assert_eq!(Class::Normal.inherit(Class::Background), Class::Normal);
        assert_eq!(Class::from_u64(3), None);
        let configured = [Class::Background, Class::Background, Class::Interactive];
        let mut effective = configured;
        Class::donate(&mut effective, &[0, 1 << 0, 1 << 1]);
        assert_eq!(effective, [Class::Interactive; 3]);
        effective = configured;
        Class::donate(&mut effective, &[0; 3]);
        assert_eq!(effective, configured);
    }
}
