# Cuter Code Standards Rollout Plan (0.1.83+)

> Agentic workers: execute inline. Keep each task independently testable; do not big-bang unrelated formatting before root-host code fixes.

**Goal:** Adopt `docs/code-standards` with explicit rulings, fix recent root-host code first, land automation gates, then batch legacy debt.

## Constraints
- Existing stable behavior is frozen; every code change runs tests + clippy.
- Archive exceptions with rule id, reason, risk, expiry in `docs/CODE-STANDARDS-COMPLIANCE.md`.
- No new dependency without confirmation. Logging stays `log` by documented exception.
- Formatting: fix touched/new code now; after functional edits run workspace rustfmt once and keep `cargo fmt --all --check` green (uncommitted tree makes phased formatting diff unavoidable).
- `unsafe` keeps SAFETY; no behavior change to Win32 window order.

## Tasks
1. **Rulings + baseline doc**: create `docs/CODE-STANDARDS-COMPLIANCE.md` recording baseline metrics (fmt 551 hunks/41 files; log 207 / tracing 0; >50 lines 83; >4 params 74; bool params 31; let _ 86; env 9), decisions: logging Rule-Exception (`RUST-LOG-01..04`, custom rolling logger + probes; expiry 0.2.0 or next logging rewrite), CLI stdout exception, fmt full pass policy, phased function split.
2. **Root-host new-code cleanup**:
   - Replace bool params in `desktop.rs` helpers with enums `WindowLayer`, `WindowVisibility`, `CloakState`.
   - Replace `RootOverlayState.painted` + phases with `RootOverlayPhase::Painted`; replace two root-settings bools with `RootSettingsReveal { Idle, WaitingPaint, Painted }`.
   - Replace detached focus retry thread with Context timer + shared `Instant` schedule (`OVERLAY_FOCUS_RETRY = 32ms` const), handled in `logic`; no orphan thread.
   - Turn `_ = UiWake::...` ignores into checked/logged failures; name constants (title, env var).
   - Move `CUTER_OVERLAY_DEFERRED` read to a single startup/config helper (or document explicit env exception if deliberately runtime switch; prefer startup).
3. **Automation gates**:
   - Add `rustfmt.toml`; run `cargo fmt --all`; verify diff is formatting-only (tests/clippy).
   - Add `#![warn(missing_docs)]` to libs/bin once warnings counted/addressed or scoped; if not zero, register phased baseline explicitly (no fake green).
   - CI: add fmt job, MSRV 1.88 job, cargo-audit and cargo-deny jobs; add `deny.toml`. Validate YAML; note network-only jobs not run locally.
4. **Batch legacy**: after gates, split at least one high-risk oversized function (e.g. `app.rs::declare_viewports` or `toolbar.rs::draw_icon`) OR document why not this release; never mix behavior changes. Start with pure extraction covered by tests.
5. **Verify/release**: tests/clippy/fmt, docs refs/audit, bump 0.1.83, build release+portable+setup, update CHANGELOG/RELEASES/README/HANDOFF/BUG-AUDIT/standards compliance. Real smoke root-host `--capture` + Esc if feasible.

## Ledger
- Baseline scan: 47 rs files/44,163 lines; product src non-test log 207, tracing 0; let _ 86; env 9; fmt 551 hunks/41 files; >50 lines approx83; >4 params approx74; bool-param funcs31.
