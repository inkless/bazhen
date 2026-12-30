//! The daemon's binary: the core, and the layers it runs beside it.

use bazhen_daemon::layer::Layer;

/// The layers the daemon runs beside its core, their migrations run in this order after the
/// core's. A layer that shipped stays: its tables are in users' databases.
pub static LAYERS: [Layer; 1] = [bazhen_work::layer()];

#[cfg(test)]
mod carried;
#[cfg(test)]
mod schema;
#[cfg(test)]
mod shipped;
#[cfg(test)]
mod starts;
#[cfg(test)]
mod workflow_schema;
