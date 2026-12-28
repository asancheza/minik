use crate::ffi::OsString;
use crate::fmt;

pub struct Args {
    inner: crate::vec::IntoIter<OsString>,
}

pub fn args() -> Args {
    let vector = crate::sys::pal::text_vector::<512>(148, 128)
        .unwrap_or_else(|error| panic!("Minik GET_ARGV: {error}"));
    Args {
        inner: vector
            .into_iter()
            .map(OsString::from)
            .collect::<Vec<_>>()
            .into_iter(),
    }
}

impl fmt::Debug for Args {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.inner.as_slice()).finish()
    }
}

impl Iterator for Args {
    type Item = OsString;
    fn next(&mut self) -> Option<OsString> {
        self.inner.next()
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl DoubleEndedIterator for Args {
    fn next_back(&mut self) -> Option<OsString> {
        self.inner.next_back()
    }
}

impl ExactSizeIterator for Args {
    fn len(&self) -> usize {
        self.inner.len()
    }
}
