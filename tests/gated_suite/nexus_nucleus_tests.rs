//! Compile-time guarantees of the Nexus one-shot kernel (`nexus::nucleus`).
//!
//! A missing handler is covered by the `compile_fail,E0599` doctest on
//! `Programma::run`: rustdoc checks the error code only, whereas a pinned
//! `.stderr` would print whichever English alias of the row types is visible,
//! and that changes with the enabled feature set.

#![cfg(feature = "nexus")]

/// A handler that resumes a continuation twice is rejected (E0382).
#[test]
fn ui_nexus_double_resume_is_rejected() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/nexus_double_resume.rs");
}
