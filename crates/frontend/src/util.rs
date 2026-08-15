//! Cross-feature helpers: the read side ([`load`]) and the write side
//! ([`mutate`]) of every page, plus date, number, and debounce formatting.

pub mod date;
pub mod debounce;
pub mod format;
pub mod load;
pub mod mutate;
