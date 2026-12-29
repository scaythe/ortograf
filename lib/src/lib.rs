//! Restores the standard spelling of French typed in a simplified spelling.
//!
//! The correction is a chain of steps. Each one only needs the result of the
//! one before it, and can be used alone:
//!
//! 1. [`tokens`] splits a text into words and other parts
//! 2. [`readings`] lists the possible readings of each word, from a dictionary
//! 3. [`choice`] chooses the most probable readings, from statistics
//! 4. [`capitals`] writes the capitals of the sentences
//! 5. [`output`] writes the result in a format
//!
//! [`correction`] runs the steps 1 to 4 together. [`sources`] downloads what the
//! [`model`] is built from, which holds the dictionary and the statistics.

pub mod capitals;
pub mod categories;
pub mod choice;
pub mod correction;
pub mod corrector;
mod counts;
pub mod deviations;
pub mod dictionary;
mod documentation;
mod elision;
pub mod evaluation;
pub mod graphemes;
mod misspellings;
pub mod model;
pub mod output;
pub mod pronouncer;
pub mod pronunciation;
pub mod readings;
mod sequences;
pub mod settings;
pub mod simplify;
pub mod sources;
mod spelling;
pub mod statistics;
pub mod tokens;
pub mod user_files;
mod verb_forms;
mod words;

pub const DESCRIPTION: &str = env!("CARGO_PKG_DESCRIPTION");
/// The version given to the compilation, which only the releases have.
pub const VERSION: &str = match option_env!("ORTOGRAF_VERSION") {
    Some(version) => version,
    None => "development",
};
