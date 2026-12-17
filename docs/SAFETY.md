# Safety

Service-mode access can permanently corrupt calibration data or render a camera unusable. These rules are mandatory, not advisory.

## Rules

1. **Donor body first.** Never test a new write path on a camera you rely on. Use a sacrificial body where possible.
2. **Baseline before anything.** Record firmware version, serials, counters, AF values and settings through the normal UI before connecting.
3. **Full backup.** Before any write, dump every accessible region to `backups/<model>_<serial>/<date>/` and verify the dump can be read back.
4. **Dry-run default.** Every write command defaults to dry-run: compute and display the exact bytes and addresses, write nothing. An explicit flag is required to proceed.
5. **Verify identity.** Check profile and firmware with `0xFE01`/`0xFE02` before any operation; mismatches abort.
6. **Address whitelist.** Only addresses and lengths named in the active profile may be written. Unknown regions are rejected.
7. **Checksum and read-back.** Recompute checksums for modified blocks, write, read back and compare. On mismatch, restore from backup immediately.
8. **One change at a time.** Start with the least risky field; confirm in the camera UI before proceeding.
9. **Power stability.** Use a fully charged battery or the official AC adapter; never interrupt an update.

## Warranty and legal

Unauthorised repair or modification may void Nikon warranty coverage and may render the body ineligible for factory service. The project provides no warranty and assumes no liability for damage. See the Nikon self-service repair terms cited in [RESEARCH.md](RESEARCH.md).

## Error-log reset

Resetting the error log destroys diagnostic history. Take a full dump of the log region and store it in the backup directory before resetting.

## AF Fine-Tune calibration

The user-assisted flow is the default: the tool measures and proposes a value, the user sets it in the camera menu. Automatic writes through service memory are experimental, gated by the same backup/dry-run/read-back rules, and must never be the default path.
