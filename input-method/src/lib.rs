//! Corrects a text while it is typed in another application.
//!
//! [`composition`] and [`session`] do not depend on the system. [`ibus`] connects
//! them to the applications, through the input method framework of Linux
//! desktops.

mod composition;
mod ibus;
mod session;

pub use ibus::installation::{NEXT_STEP, install};
pub use ibus::run;
