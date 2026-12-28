# Research sources and verification status

## Firmware

- `D800_0111.bin` (local under `misc/`, gitignored). SHA-256 `fc1273aafd9787a665f662224e4b1aa1e0ff12a5af7befb1e3ec5cd112f6f0ab`, verified against `iampaulc/nikon-d800-firmware-tools` README. That repository contains a Ghidra 12.2 C decompilation (28,914 functions) and decrypt/repack tooling, but **no license file** — research reference only.
- D800 container decrypted with `open-camera-firmware` (`info/unpack --brand nikon`): modules `a630m011100.bin` (offset `0x70`, 1,048,578 bytes) and `b630111b.bin` (offset `0x100072`, 14,811,136 bytes). Decrypted B firmware contains AF Fine-Tune menu strings (e.g. `AF fine-tune (On/Off)` at module offset `0xb0bf8a`), confirming user AF Fine-Tune exists on this body. Service-opcode immediates do not appear in the decompiled C (negative result); error-detail text strings are absent from the firmware, implying the camera stores codes/counters and tools supply the text. Findings in [models/d800_1.11.md](models/d800_1.11.md).
- D90 firmware: `D90_0101.bin` (local, gitignored), 7,864,322 bytes, SHA-256 `623906f285c656a7c6e4f3cecd26bc5e2b6da38ba07f0cc76a235f7e524814af`. Header string `D90  Firmware A Copyright Nikon Corp.`; version string `PVer.1.01a D90  2014/07/18 This version is not tested` at file offset `0x20ac49`. Findings in [models/d90_1.01.md](models/d90_1.01.md).
- D90 USB PID `0x0421` in PTP mode, from libgphoto2's `camlibs/ptp2/library.c` camera table (VID `0x04B0`).
- D80 (live capture 2026-12-28): USB PID `0x0412` in PTP mode (`0x0411` is mass-storage), DeviceInfo model `D80` version `V1.11`, service identification works (`FE01` → `111 `, `FE02` → `D80 `). Third profile added as `profiles/d80.toml`; findings in [models/d80_1.11.md](models/d80_1.11.md).
- [janibert1/nikon-d80-firmware-lab](https://github.com/janibert1/nikon-d80-firmware-lab) (MIT): D80 v1.11 FR80 disassembler/scanner, emulator, and architecture docs. Establishes `BD800111.bin` is plaintext (VA = file + `0x40000`), SDRAM settings at `0x87DExxxx`, flash-journal banks, and the PTP table at file `0x9B624`. Reusable under MIT with attribution; no Nikon binaries included upstream.
- D90 does **not** offer user-facing AF Fine-Tune (Nikon's AF Fine-Tune list excludes it, and its firmware menu strings contain no AF Fine-Tune entry). This is a camera limitation, not missing research data. Service-level **AF Shift** is a separate feature and may still exist on the D90; undecoded so far.
- Local service manuals (kept outside git, cited by filename only): `8e6b3766fe75170d-nikon-d800-parts-list.pdf` (D800 parts list) and `nikon_d90_sm.pdf` (D90 service manual).
- `simeonpilgrim/nikon-firmware-tools`: C# `NikonDump`, `NikonFlags`, `CameraModels`, IDA plugins, firmware decode tools, Wireshark patches, emulator. No license file — research reference only.
- Nikon firmware download centre: official firmware files and update instructions.

## Protocol

- `gphoto`/`libgphoto2`: PTP/MTP documentation, D800 support for capture/liveview/config (no service operations). Library LGPL, CLI GPL.
- `nickel110/libptp2`: GPL-3.0 basic PTP operations.
- `Ekrynox/Nikon-Ekrynox-SDK`: MIT, C++/C#, Windows WPD remote control, no service functions.
- `Tauber01/ZENCHE`: MIT, cross-platform camera control and transfer, no service functions.
- `mmattes/ptpip`: Apache-2.0, Python PTP/IP transport.
- Nikon Hacker wiki: firmware internals, address maps, service-software experiments (D7000 AF shift, flash ROM dumps).
- USB descriptors and endpoint layout were cross-checked against public `lsusb` captures of a D800 in PTP mode.

## Commercial tools

- Tornado NKN: closed-source Nikon service tool, $40/5 days or $150/30 days, Windows only, online activation, telemetry. EULA: licensed not sold, non-transferable, max two instances, no commercial use without a separate agreement, **no reverse engineering**, Russian law. We must not derive anything from this product; it was never available locally.
- Tornado SCF: free read-only counter viewer; proprietary.
- Reikan FoCal: consumer AF calibration, Pro £69.95/$99.95, proprietary. Public documentation describes the four-step workflow (connect, target setup, calibrate at multiple fine-tune values, result with accept/reject) and User Assisted Mode for Nikon bodies, which cannot set AF Fine-Tune over USB.

## Nikon service terms

- Nikon factory maintenance packages are sold as services, not software licences (Nikon USA Basic $56.99 / Standard $79.99 / Premium $96.99; Nikon Canada from $39 / $129).
- Nikon Self Service Repair provides service manuals and parts for selected products only, with explicit warranty and liability warnings.

## Verification status

| Claim | Status |
|---|---|
| USB VID/PID, class 6/protocol 1, bulk endpoints | Verified from public captures |
| Opcode numbers and ENTER_SERVICE behaviour | Verified from open-source implementation |
| D800 decompilation matches local firmware | Verified by SHA-256 |
| Exact vendor-opcode transport path | Hypothesis; pending capture/decoder |
| Per-model memory maps, error-log layout, calibration schemas | To be derived from firmware + service manuals |
| D90 capabilities and profile values | To be derived from local firmware + manual |
