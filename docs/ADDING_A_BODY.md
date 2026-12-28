# Adding a new body: contributor manual

This manual walks an open-source contributor through adding support for a
camera model the toolbox does not yet cover. It describes the full path:
identifying the body, writing the profile, discovering its EEPROM status
fields, documenting the findings, and passing every gate the project has
before a profile is accepted.

Read [SAFETY.md](SAFETY.md) first — read-only diagnostics are the project's
must-have, and a contributor PR must never degrade the read path or add
ungated writes. Also read [PROFILE_FORMAT.md](PROFILE_FORMAT.md) for the
formal schema reference; this manual is the procedural companion to it.

## Design constraints you must respect

1. **Profiles, not code.** Camera-specific knowledge (model names, USB PIDs,
   EEPROM addresses) lives only in `profiles/<model>_<firmware>.toml` and in
   `docs/models/`. Rust source is generic. `tools/check_genericity.py` fails
   CI if a real model name, PID or firmware version leaks into any `*.rs`
   file.
2. **One profile per model/firmware pair.** A firmware update gets a new
   file; old profiles are retained.
3. **Reads first.** A profile is accepted once identity matching and the
   read-only diagnostics (`info`, `status`) work. Adjustment features
   (AF fine-tune, resets) are nice-to-haves and are reviewed separately.
4. **CLI/GUI parity.** Whatever the CLI can show, the GUI must show.
   Both render from the same `nikon-app` layer, so filling the profile
   fields correctly gives you parity for free — do not add GUI-only logic.
5. **Donor-body evidence.** Every address you put into a profile must be
   verified against the physical body with the documented diff procedure
   (below). A plausible-looking address from a random forum post is not
   evidence.

## What you need

- The camera itself (the "donor body") with a charged battery, USB cable,
  and PTP mode enabled in its menus (Nikon bodies default to mass-storage;
  the toolbox enumerates only PTP-mode PIDs).
- A development checkout: `cargo` (Rust stable with rustfmt + clippy) and
  [`uv`](https://docs.astral.sh/uv/) for the Python tooling. Never use bare
  `pip`/`python3`; all Python runs through `uv`.
- Optionally, the firmware image for the model (dropped into `misc/`,
  which is gitignored) if you plan static analysis. Cite it by SHA-256 hash
  in the research doc, never commit it.
- Optionally [gphoto2](https://gphoto.org/) for cross-checking captures —
  useful when the body's PTP implementation stalls.

## Step 0 — Check the generation floor

The project supports **D90-class (Expeed 2) and newer** bodies. Older
generations (D80 and earlier) use a different sub-controller dialect that
the service layer does not ship support for; see ADR-013 in
[DECISIONS.md](DECISIONS.md) and the retained D80 research in
[models/d80_1.11.md](models/d80_1.11.md). Do not open a PR for a body below
the floor: it will be rejected with that ADR as the reference.

If your body is D90-class or newer, continue.

## Step 1 — Identify the body

Connect the body and run:

```sh
cargo run -q -p nikon-cli -- info
```

You will see a line like `bus 1 device 1 pid 0x0412` followed by
`warning: no profile matches this product ID`. Record:

- **USB PID** (`0x0412` above). Note that Nikon bodies expose *different*
  PIDs per USB mode (mass-storage vs PTP); only the PTP-mode PID belongs in
  the profile.
- **Firmware version**. `info` reads it from the DeviceInfo dataset when
  the body responds; if the body refuses deeper queries, get the version
  from the camera menu and confirm it later from `0xFE01`.

If `info` cannot even enumerate the body, fix the USB side first (mode
switch in the camera menu, cable, `set_active_configuration` quirks are
already handled in `nikon-ptp-usb`). Do not write a profile for a body you
cannot talk to.

## Step 2 — Create the profile skeleton

Create `profiles/<model>_<firmware>.toml` — file name lowercase, e.g.
`profiles/d7000_1.03.toml` — with the identity block only:

```toml
model = "D7000"
firmware = "1.03"
usb_pids = [0x0428]
```

Rules:

- `firmware` should match the value returned by the camera's own
  identification (`0xFE01`) where possible — the GUI/CLI warn on mismatch
  between reported and profile firmware, and the match confidence drops.
- `usb_pids` is the initial selector; the registry cross-checks the
  camera-reported identity afterwards. List every PTP-mode PID the model
  reports (some bodies expose several across firmware revisions).
- The schema rejects unknown fields (`deny_unknown_fields`), so a typo in
  a field name fails deserialization immediately instead of silently
  loading a half-profile.

Load and validate it:

```sh
cargo run -q -p nikon-cli -- info
```

You should now see `profile <model> firmware <fw> match ...`. Two match
kinds exist:

- `match Exact` — PID and camera-reported model/firmware agree.
- `match PidOnly` — PID agrees but the camera's identity couldn't be read
  (or differs). This is functional but flagged; aim for `Exact` before
  finalizing the PR.

If the firmware you report differs from what the body reports, expect a
warning line. Either the profile's `firmware` is wrong, or the body's
reported version needs its own profile file.

## Step 3 — Discover the status fields (counter hunt)

This is the real work. The goal is to find, in the sub-controller EEPROM:

| Profile field | Meaning | Type |
|---|---|---|
| `shutter_count_address` | Lifetime release total, big-endian u32 | required for a useful `status` |
| `error_event_count_address` | u8 error-event counter | optional |
| `event_stamp_range` | inclusive range of the rolling per-event stamp | optional |
| `timestamp_range` | inclusive range of the obfuscated timestamp | optional |

The service layer reads the sub-controller EEPROM over the vendor service
protocol: a session enters service mode, suspends the sub-controller
(`0x53 0x53`), issues the EEPROM read, resumes the sub-controller
(`0x51 0x51`) — always, on success and error paths — and exits service
mode. The supported dialect (D90-class) sends bare command bytes. The
addresses are 16-bit EEPROM space.

### 3.1 Baseline dump

Dump a window of the EEPROM to a file. With no existing scan tooling for a
new body, start from the known-good read path: `read_eeprom` reads up to
128 bytes per call through `ServiceSession`. A convenient way is the
`readprobe` example (adjust `--addr` per chunk):

```sh
cargo run -q -p nikon-ptp-usb --example readprobe -- \
  --op eepromread --addr 0x0 --len 128
```

Write a small loop (like `tools/`-style scripts used during research) that
walks the EEPROM in 128-byte chunks and concatenates the `data_hex=` lines
into one binary. Save it as the **baseline**.

> **Warning — wedge risk.** Killing a process between suspend and resume
> leaves the sub-controller suspended: the power button stops responding
> until the battery is pulled. Every read you perform must complete the
> resume step; if you write a scan script, install a signal handler that
> resumes + exits service on SIGTERM/SIGINT, and abort on the first failed
> chunk instead of spinning. This is not theoretical — it cost two battery
> pulls on the D80.

### 3.2 Shot batches and diffs

Then, with the body still connected:

1. Take a known number of shots — e.g. 5, no flash, single shot mode.
2. Dump the same EEPROM window again.
3. Diff the two binaries page-wise. Working counter candidates advance by
   exactly the shot count.

Keep a table like the D800 research did:

```text
0x74 u32be: 10425 -> 10430 (+5)   ✓ candidate
0x5E u32be: unchanged            ✗
0x71 u8:    +5                   ✓ companion
```

### 3.3 Verification (the gate)

An address enters the profile only after:

1. **Repeat with a different batch.** Fire a different count (e.g. 3) and
   confirm the delta is exactly 3. One coincidence is not evidence.
2. **Flash shots.** Repeat with flash-enabled shots. On the D800 this
   proved the lifetime counter counts *every* release, and identified
   which companions were flash-state flags instead of counters.
3. **EXIF cross-validation.** Shoot NEFs, read the shutter-count EXIF tag
   (gphoto2 or ExifTool), and compare. Know the caveat: the D800's EXIF
   tag turned out to be *stale/periodic*, not per-shot — the EEPROM value
   is the accurate source. Document what you find for your body.
4. **Mirroring check.** Some bodies mirror the counter across EEPROM
   pages (the D800 mirrors a 512-byte page 8 times at 0x400 stride). Note
   the mirror layout in the research doc; the profile needs only the
   canonical address.

Field semantics matter as much as the numbers. `error_event_count_address`
should be labeled only if you can distinguish it from a generic event
counter (the D90's semantics came from a controlled corpus; the D800's
0x71/0x77 are currently inferred and labeled as such in the docs).

### 3.4 If the counter is not in the EEPROM

Some bodies keep the lifetime total in the main firmware image (B-side)
instead. Then the discovery work moves to static analysis of the firmware
image in `misc/` (Ghidra with the FR processor module is what the project
used; see [RESEARCH.md](RESEARCH.md) for sources). That is a heavier path:
budget for it, document every step in `docs/models/`, and if you cannot
complete it, stop at the identity-only profile — an honest `info`-only
profile beats a guessed address.

## Step 4 — Fill the status fields and verify end-to-end

Add the verified addresses to the profile:

```toml
shutter_count_address = 0x74
error_event_count_address = 0x71
event_stamp_range = [0x77, 0x77]
timestamp_range = [0x7E, 0x7E]
```

Verify both front-ends:

```sh
cargo run -q -p nikon-cli -- status
cargo run -q -p nikon-gui   # Counters tab -> Read counters
```

`status` performs **one** service session for the body: it reads the
shutter counter, the error-event counter and both stamp ranges, then
exits service. Confirm the values match your last diff, and confirm the
GUI card shows the same numbers.

If a field's read fails but others succeed, `status` reports
`unavailable` for that field — do not remove a working field to make the
error go away; investigate the address.

## Step 5 — Memory regions (optional, for `dump-all`)

`[addresses]` names logical EEPROM locations; `memory_regions` declares
what `dump-all` backs up. Each region selects its read operation:

```toml
[addresses]
# name = 0x0000

[[memory_regions]]
name = "sub-eeprom"
operation = "fe31"        # "fe31" (base-relative) or "fe34" (absolute)
address = 0x0000
length = 0x0800
```

`dump-all` writes `backups/<model>_<serial>/<timestamp>/`. Dumps are a
safety net for future work; declare only regions you have actually read
successfully, and keep the total read time sane (each region is a full
service session).

## Step 6 — Document the body

Create `docs/models/<model>_<firmware>.md` (see `docs/models/d90_1.01.md`
for the expected shape) covering:

- **Identification**: model, firmware, PTP-mode PID(s), mode-switch notes.
- **Profile status**: which fields are verified vs inferred.
- **Findings**: the diff table, mirroring layout, EXIF cross-validation
  results, any static-analysis trail.
- **Verification history**: dated entries, e.g. "3-flash-shot batch
  advanced 0x74 by +3".
- If you used firmware images or service manuals, cite them by hash and
  keep the files in gitignored `misc/`.

Update [RESEARCH.md](RESEARCH.md) verification-status tables if your work
changes the confidence of a protocol-level claim.

## Step 7 — The PR checklist

Every item is enforced in CI (`ci.yml`); run them locally first:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
uv run --frozen --directory tools python check_genericity.py ..
```

Plus the review gates that CI cannot check:

- [ ] Profile file named `<model>_<firmware>.toml`, schema-valid, no
      invented fields.
- [ ] Every non-`None` status address justified in `docs/models/` with a
      diff table (two different batch sizes minimum, flash batch noted).
- [ ] No Rust changes required for a read-only profile. If your PR
      touches `crates/`, say why in the PR description — the default is
      that you shouldn't need to.
- [ ] `info` reaches `match Exact` against the real body (screenshot or
      pasted output in the PR).
- [ ] `status` output pasted, showing the live shutter count.
- [ ] SPDX headers intact on any file you did touch; dual
      `MIT OR Apache-2.0` licensing respected.
- [ ] Clean-room discipline: nothing copied from unlicensed or
      GPL-only sources; knowledge-only references cited in docs.

## Troubleshooting

| Symptom | Likely cause | Action |
|---|---|---|
| `Operation timed out` on the first read after connect | Body asleep or half-wedged | Power-cycle; re-run `info` |
| Power button unresponsive | Sub-controller left suspended (killed process mid-read) | Battery pull; then fix the script's signal handling |
| `match PidOnly` with a warning | Profile `firmware` differs from reported identity | Correct the profile or check for a firmware-specific PID |
| `no profile matches this product ID` | Wrong USB mode or missing PID | Switch body to PTP mode; add the PTP-mode PID to `usb_pids` |
| EEPROM read returns all zeros for every address | Wrong dialect (header-framed sub-controller) | Out of scope for the bare-dialect service layer; document the body and open a research issue instead of a profile PR |
| Read hangs for a specific address range forever | Sub-controller refuses the address; the FR side has no timeout (see D80 research) | Skip the address; battery pull if wedged |

## Summary of the expected PR shape

A minimal accepted contribution is:

1. `profiles/<model>_<firmware>.toml` — identity + verified status fields.
2. `docs/models/<model>_<firmware>.md` — identification, evidence, history.
3. Possibly `docs/RESEARCH.md` / `docs/PROTOCOL.md` touches.
4. **No changes under `crates/`** — that is the whole point of the
   profile-driven design. If you needed them, the PR description must
   justify every one.
