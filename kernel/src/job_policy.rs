//! Admission is separate from the kernel gate: every poll still owns that gate.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Domain {
    #[default]
    Exclusive,
    OwnedIo,
    Socket(u64),
    Leaf,
}

#[derive(Clone, Copy)]
pub struct Job {
    pub owner: usize,
    pub order: u64,
    pub domain: Domain,
    pub active: bool,
}

pub fn blocks(holder: Job, waiter: Job) -> bool {
    holder.owner == waiter.owner
        && (holder.domain == Domain::Exclusive
            || waiter.domain == Domain::Exclusive
            || matches!((holder.domain, waiter.domain), (Domain::Socket(a), Domain::Socket(b)) if a == b))
}

pub fn waits_for(waiter: Job, holder: Job) -> bool {
    holder.active && blocks(holder, waiter)
        || holder.owner == waiter.owner
            && holder.domain == Domain::Exclusive
            && holder.order < waiter.order
}

pub fn admitted(index: usize, jobs: &[Option<Job>]) -> bool {
    let Some(job) = jobs[index] else { return false };
    if job.active {
        return true;
    }
    !jobs
        .iter()
        .enumerate()
        .any(|(other, entry)| other != index && entry.is_some_and(|peer| waits_for(job, peer)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(owner: usize, order: u64, domain: Domain, active: bool) -> Option<Job> {
        Some(Job {
            owner,
            order,
            domain,
            active,
        })
    }

    #[test]
    fn independent_handles_and_owned_io_progress_but_same_handle_waits() {
        let jobs = [
            job(1, 1, Domain::Socket(10), true),
            job(1, 2, Domain::Socket(11), false),
            job(1, 3, Domain::Socket(10), false),
            job(1, 4, Domain::OwnedIo, false),
            job(1, 5, Domain::Leaf, false),
        ];
        assert!(admitted(1, &jobs));
        assert!(!admitted(2, &jobs));
        assert!(admitted(3, &jobs));
        assert!(admitted(4, &jobs));
    }

    #[test]
    fn mutations_wait_for_all_active_jobs_and_block_later_admissions() {
        let mut jobs = [
            job(1, 1, Domain::Socket(10), true),
            job(1, 2, Domain::OwnedIo, true),
            job(1, 3, Domain::Exclusive, false),
            job(1, 4, Domain::Socket(11), false),
            job(2, 5, Domain::Exclusive, false),
        ];
        assert!(!admitted(2, &jobs));
        assert!(!admitted(3, &jobs));
        assert!(admitted(4, &jobs));
        assert!(waits_for(jobs[3].unwrap(), jobs[2].unwrap()));
        assert!(waits_for(jobs[2].unwrap(), jobs[0].unwrap()));
        jobs[0] = None;
        assert!(!admitted(2, &jobs));
        jobs[1] = None;
        assert!(admitted(2, &jobs));
    }

    #[test]
    fn exclusive_borrow_prevents_even_leaf_copyout_until_it_is_dropped() {
        let mut jobs = [
            job(1, 1, Domain::Exclusive, true),
            job(1, 2, Domain::Leaf, false),
        ];
        assert!(admitted(0, &jobs));
        assert!(!admitted(1, &jobs));
        jobs[0] = None;
        assert!(admitted(1, &jobs));
    }
}
