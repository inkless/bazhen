//! The holder soak: a real daemon on holders under hours of load and churn, and the verdict on what
//! it recorded (docs/standards/testing.md § The holder soak).

pub mod event;
mod js;
pub mod judge;
pub mod profile;
pub mod run;
pub mod sample;
pub mod screen;
pub mod worker;
