## Summary

- What changed and why?
- Related spec / constraint IDs (`CON-*`, `INV-*`, `IF-*`) or issue links:

## Verification

- [ ] `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings)
- [ ] `cargo test --workspace` (all passing)
- [ ] `cargo run -p multitool -- docs check` (`the documentation and the journal agree`)
- [ ] `cd apps/ultimatool && npm run test && npm run build` (if desktop UI changed)
