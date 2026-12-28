# Documentation index

- [PROJECT_PLAN.md](PROJECT_PLAN.md) — scope, phases, risks, prior art, definition of done.
- [IMPLEMENTATION_PLAN.md](IMPLEMENTATION_PLAN.md) — task-level execution plan with files, tests and exit criteria.
- [ARCHITECTURE.md](ARCHITECTURE.md) — crate boundaries, data flow, genericity rule.
- [PROTOCOL.md](PROTOCOL.md) — PTP/MTP opcodes, transport, session flow.
- [PROFILE_FORMAT.md](PROFILE_FORMAT.md) — camera profile TOML schema.
- [ADDING_A_BODY.md](ADDING_A_BODY.md) — contributor manual: how to add a profile for a new camera.
- [SAFETY.md](SAFETY.md) — backup, dry-run, write safety, warranty notes.
- [RESEARCH.md](RESEARCH.md) — sources, verification status, licenses.
- [DECISIONS.md](DECISIONS.md) — architecture and process decisions.

Per-model findings go in `docs/models/<model>_<firmware>.md` when each profile is derived.

Firmware binaries and service manuals are kept outside version control; only their paths, hashes and citations are recorded here. Python tooling is managed with `uv` from `tools/`.
