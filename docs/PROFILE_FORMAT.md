# Profile format

Camera-specific data lives in `profiles/<model>_<firmware>.toml`, deserialized into the single generic `ModelProfile` type. Adding a body should require a new file, not new Rust code.

## Schema

```toml
model = "example"            # required, display/model name
firmware = "0.00"            # required, firmware version string
usb_pids = [0x0000]          # product IDs; empty until known

[addresses]                  # named address ranges/pointers (u32 values)
# name = 0x00000000

[features]                   # named boolean flags; false when absent
# user_assisted_af = true

[af_fine_tune]               # optional
min = -20                    # i16
max = 20                     # i16
menu_path = "SETUP/AF fine-tune/Saved value"
user_assisted = true         # camera cannot be set over USB
```

## Field rules

- `model` and `firmware` are required strings; `firmware` should match the value returned by `0xFE01` where possible.
- `usb_pids` is a list of `u16` product IDs used for initial profile selection; final confirmation comes from `0xFE01`/`0xFE02`.
- `addresses` maps stable logical names (for example a block name) to absolute addresses or base pointers. Code refers to the logical name, never a literal address.
- `features` carries per-model behaviour flags. A flag must map to a named module or generic branch in code; it must never be a disguised model-name check.
- `af_fine_tune` is optional. Absence means the feature is unsupported for that profile. `menu_path` and `user_assisted` drive the calibration wizard text and flow.
- Unknown fields are rejected by deserialization, so typos surface immediately.

## Selection

`ProfileRegistry::load_dir` loads every `*.toml` in the profiles directory. `find_by_pid` narrows candidates from the USB descriptor; `find_by_model` cross-checks the camera's own identification response. If no profile matches, the tool refuses to proceed with service operations.

## Versioning

One profile per model/firmware pair. A firmware update should produce a new file; old profiles are retained for reference. Future schema changes should add optional fields with defaults so existing profiles continue to load.

## Genericity

Real model names and constants appear only here, in test fixtures and in `docs/models/`. `tools/check_genericity.py` fails CI if one leaks into `*.rs`.

## Procedure

For the full walkthrough of adding a new camera — identification, counter discovery, verification gates and the PR checklist — see [ADDING_A_BODY.md](ADDING_A_BODY.md).
