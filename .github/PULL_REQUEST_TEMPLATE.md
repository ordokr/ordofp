**What this changes and why**

**Verification** (GitHub Actions runs `cargo run -p xtask -- all`; a green local gate is still required)

- [ ] `cargo run -p xtask -- all` passes locally
- [ ] `cargo run -p xtask -- deep` (Miri + fuzz smoke) if `unsafe` was touched
- [ ] New public APIs have doc comments with a runnable example
