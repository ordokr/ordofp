//! Compile-time guarantees of the Nexus one-shot kernel (`nexus::nucleus`).

#![cfg(feature = "nexus")]

/// A missing handler and a double resumption are rejected by the compiler.
#[test]
fn ui_nexus_kernel_rejections() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/nexus_missing_handler.rs");
    t.compile_fail("tests/ui/nexus_double_resume.rs");
}
