# Baking Powder Tests

Tests for the app in `../Baking Powder`.

- Add or change tests only when the owner asks; the owner runs everything.
- Commit and push very often: every new or changed test file the moment it compiles, before running anything. Never leave work uncommitted.
- `cargo test` runs it all. `tests/health.rs` runs `health.sh`, so a failing health check, or dead code found by `dead.sh`, fails the suite.
