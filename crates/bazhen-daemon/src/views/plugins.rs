//! The `plugins` view, which [`crate::plugins`] builds.

use bazhen_protocol::views::{JsonObject, ViewBody};
use bazhen_store::{Reads, ViewerClass};

use super::{BuildError, Inputs, body_of};
use crate::plugins::{Unshown, view};

impl From<Unshown> for BuildError {
    fn from(err: Unshown) -> Self {
        match err {
            Unshown::Store(err) => err.into(),
            Unshown::Device => Self::Shape,
        }
    }
}

pub(super) fn build(
    reads: Reads<'_>,
    inputs: &Inputs,
    _: &JsonObject,
    _: ViewerClass,
) -> Result<ViewBody, BuildError> {
    body_of(&view(reads, &inputs.plugins)?)
}
