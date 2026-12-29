use core::{cell::Cell, fmt};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub spans: u64,
    pub physical_pixels: u64,
    pub surface_samples: u64,
}

#[derive(Clone, Copy)]
pub enum Reason {
    Startup,
    Loading,
    Navigation,
    Video,
    VideoControls,
    CursorOld,
    CursorNew,
    ExternalDamage,
    Dirty,
    Widget,
}
impl Reason {
    pub fn label(self) -> &'static str {
        match self {
            Self::Startup => "startup",
            Self::Loading => "loading",
            Self::Navigation => "navigation",
            Self::Video => "video",
            Self::VideoControls => "video-controls",
            Self::CursorOld => "cursor-old",
            Self::CursorNew => "cursor-new",
            Self::ExternalDamage => "external-damage",
            Self::Dirty => "wm-dirty",
            Self::Widget => "widget",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Compose,
    Present,
}
impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Compose => "compose",
            Self::Present => "present",
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
pub struct Failure<E> {
    pub stage: Stage,
    pub error: E,
}

pub struct Trace {
    counts: Cell<Counts>,
    next: Cell<u64>,
    enabled: bool,
    active: Cell<bool>,
}

// Includes the caller's optional (id, start-ms) ticket and final counter copy.
const _: () = assert!(
    core::mem::size_of::<Trace>()
        + core::mem::size_of::<Option<(u64, u64)>>()
        + core::mem::size_of::<Counts>()
        <= 128
);

impl Trace {
    pub const fn new(enabled: bool) -> Self {
        Self {
            counts: Cell::new(Counts {
                spans: 0,
                physical_pixels: 0,
                surface_samples: 0,
            }),
            next: Cell::new(0),
            enabled,
            active: Cell::new(false),
        }
    }
    pub fn begin(&self) -> Option<u64> {
        if !self.enabled {
            return None;
        }
        assert!(!self.active.get(), "nested WM paint trace");
        let id = self
            .next
            .get()
            .checked_add(1)
            .expect("WM paint id exhausted");
        self.next.set(id);
        self.counts.set(Counts::default());
        self.active.set(true);
        Some(id)
    }
    pub fn sampler(&self) -> Option<&Self> {
        self.active.get().then_some(self)
    }
    pub fn surface_samples(&self, samples: usize) {
        let mut counts = self.counts.get();
        counts.surface_samples += samples as u64;
        self.counts.set(counts);
    }
    pub fn span<E>(&self, pixels: usize, submit: impl FnOnce() -> Result<(), E>) -> Result<(), E> {
        submit()?;
        if self.active.get() {
            let mut counts = self.counts.get();
            counts.spans += 1;
            counts.physical_pixels += pixels as u64;
            self.counts.set(counts);
        }
        Ok(())
    }
    pub fn submit<T, E>(
        &self,
        compose: impl FnOnce() -> Result<T, E>,
        present: impl FnOnce() -> Result<(), E>,
    ) -> (Result<T, Failure<E>>, Counts) {
        let result = compose()
            .map_err(|error| Failure {
                stage: Stage::Compose,
                error,
            })
            .and_then(|value| {
                present().map(|()| value).map_err(|error| Failure {
                    stage: Stage::Present,
                    error,
                })
            });
        let counts = if self.active.get() {
            self.active.set(false);
            self.counts.get()
        } else {
            Counts::default()
        };
        (result, counts)
    }
}

pub struct Regions<'a>(pub &'a [minik_gui::Box2]);
impl fmt::Display for Regions<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, r) in self.0.iter().enumerate() {
            if i != 0 {
                f.write_str(";")?;
            }
            write!(f, "{},{},{},{}", r.x, r.y, r.w, r.h)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::{cell::RefCell, vec::Vec};

    #[test]
    fn successful_spans_and_end_follow_actual_submission() {
        std::println!(
            "host diagnostic records: state={} ticket={} final-counts={}",
            core::mem::size_of::<Trace>(),
            core::mem::size_of::<Option<(u64, u64)>>(),
            core::mem::size_of::<Counts>(),
        );
        let trace = Trace::new(true);
        let order = RefCell::new(Vec::new());
        assert_eq!(trace.begin(), Some(1));
        let (result, counts) = trace.submit(
            || {
                trace.span(17, || {
                    order.borrow_mut().push("span-ok");
                    assert_eq!(trace.counts.get().spans, 0);
                    Ok::<_, u64>(())
                })?;
                trace.sampler().unwrap().surface_samples(9);
                Ok::<_, u64>(42)
            },
            || {
                order.borrow_mut().push("present-ok");
                assert!(trace.sampler().is_some());
                Ok(())
            },
        );
        assert_eq!(result, Ok(42));
        assert_eq!(*order.borrow(), ["span-ok", "present-ok"]);
        assert_eq!(
            counts,
            Counts {
                spans: 1,
                physical_pixels: 17,
                surface_samples: 9
            }
        );
        assert!(trace.sampler().is_none());
        assert_eq!(trace.begin(), Some(2));
        assert_eq!(
            trace.submit(|| Ok::<_, u64>(()), || Ok(())).1,
            Counts::default()
        );
    }

    #[test]
    fn span_and_present_failures_keep_real_errors_and_partial_counts() {
        let trace = Trace::new(true);
        trace.begin();
        let (result, counts) = trace.submit(
            || {
                trace.span(960, || Ok::<_, i32>(()))?;
                trace.span(23, || Err(71))
            },
            || panic!("must not present after failed span"),
        );
        assert_eq!(
            result,
            Err(Failure {
                stage: Stage::Compose,
                error: 71
            })
        );
        assert_eq!(
            counts,
            Counts {
                spans: 1,
                physical_pixels: 960,
                surface_samples: 0
            }
        );
        assert!(trace.sampler().is_none());
        trace.begin();
        let (result, counts) = trace.submit(|| trace.span(23, || Ok(())), || Err(94));
        assert_eq!(
            result,
            Err(Failure {
                stage: Stage::Present,
                error: 94
            })
        );
        assert_eq!(counts.physical_pixels, 23);
        assert!(trace.sampler().is_none());
    }

    #[test]
    fn disabled_trace_still_submits_but_never_enables_accounting() {
        let trace = Trace::new(false);
        assert_eq!(trace.begin(), None);
        let (result, counts) = trace.submit(
            || {
                assert!(trace.sampler().is_none());
                trace.span(960, || Ok::<_, u64>(()))
            },
            || Ok(()),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(counts, Counts::default());
        assert_eq!(trace.next.get(), 0);
        assert_eq!(trace.counts.get(), Counts::default());
    }
}
