# Decisions

| ID | Decision | Rationale |
|---|---|---|
| ADR-001 | Rust workspace with layered crates (`core → usb/models → service → app → cli/gui`) | Pure core is unit-testable; hardware I/O stays isolated; frontends cannot bypass service logic. |
| ADR-002 | Model genericity via TOML profiles; no model constants in Rust | User owns multiple bodies; adding a camera should not require code changes. Enforced by CI. |
| ADR-003 | iced 0.14 for the GUI, built alongside the CLI | Typed `Program`/`Task` architecture, cross-platform, strict feature parity through one `Command` enum. Older `Application`-trait tutorials do not apply. |
| ADR-004 | uv for all Python work (`tools/pyproject.toml`, committed `uv.lock`) | Reproducible discovery tooling; no bare `pip`/`python3`. |
| ADR-005 | Do not reverse engineer Tornado NKN | Its EULA forbids reverse engineering; the product was never available locally. All findings come from firmware and open/public sources. |
| ADR-006 | Error-log discovery via firmware analysis, not traffic sniffing | No Tornado copy and no Windows capture VM available; Ghidra decompilation of the exact firmware is available instead. |
| ADR-007 | AF Fine-Tune calibration uses User Assisted Mode by default | Nikon bodies cannot set the value over USB; service-memory writes are experimental and gated. |
| ADR-008 | Legal reuse boundary | `nikon-firmware-tools` and the D800 decompilation repo have no license: research reference only. libgphoto2 (LGPL) ideas may be used with attribution and dynamic linking; MIT/Apache dependencies are safe to link. |
| ADR-009 | Safety-first writes | Dry-run default, automatic backup, address whitelist, checksum and read-back verification, donor-body testing. |
| ADR-010 | Dual license MIT OR Apache-2.0 | Permissive distribution while keeping the option of patent grant. |
| ADR-011 | Python capture decoder is the first coding target | Unlocks protocol discovery without third-party software or a capture VM; pure software with synthetic tests. |
| ADR-012 | Firmware binaries and service manuals stay outside git | Size and licensing; only hashes, paths and citations are recorded in docs. |
| ADR-013 | Minimum supported generation: D90-class (Expeed 2 generation) and newer | The D80 was investigated extensively and dropped: its lifetime shutter total is not plainly stored in B-firmware SDRAM (sub-controller EEPROM behind an unidentified packet dialect), and it lacks the FEB1/FE34 paths supported families use. No D80 profile ships; connecting one reports "no matching profile" instead of guessing. |
| ADR-014 | Must-have = read-only diagnostics; writes/calibration are nice-to-have | The toolbox exists to inspect cameras before repair. Reading current values (identity, serial, counters, status fields) is the core requirement; adjustment features (AF Fine-Tune, AF shift, calibration writes, resets) are secondary and gated, never a prerequisite for the read path. |
