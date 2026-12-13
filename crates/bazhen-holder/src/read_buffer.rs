//! A read's scratch space, kept between reads so a turn allocates nothing.

use std::fmt;
use std::ops::{Deref, DerefMut};

/// What a read of the master or a connection lands in. It keeps the last read's bytes, the child's
/// output or what a peer typed, so its `Debug` shows only its length.
pub(crate) struct ReadBuffer(Box<[u8]>);

impl ReadBuffer {
    pub(crate) fn new(len: usize) -> Self {
        Self(vec![0; len].into_boxed_slice())
    }
}

impl Deref for ReadBuffer {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl DerefMut for ReadBuffer {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

impl fmt::Debug for ReadBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReadBuffer")
            .field("len", &self.0.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_its_length_but_never_a_byte_it_read() {
        let mut buffer = ReadBuffer::new(32);
        buffer[..19].copy_from_slice(b"export TOKEN=s3cret");
        for shown in [format!("{buffer:?}"), format!("{buffer:#?}")] {
            assert!(!shown.contains("101"), "{shown}");
            assert!(shown.contains("len: 32"), "{shown}");
        }
    }
}
