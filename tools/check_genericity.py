# SPDX-License-Identifier: MIT OR Apache-2.0

from pathlib import Path
import re
import sys

FORBIDDEN = ("D800", "D800E", "D90", "D80", "d800", "d90", "d80", "0x042A", "0x0421", "0x0412", "1.11", "1.01")
ALLOWED_DIRS = ("target", ".git")
roots = [Path(p) for p in sys.argv[1:]] or [Path(".")]
violations = []
for root in roots:
    for path in root.rglob("*.rs"):
        if any(part in ALLOWED_DIRS for part in path.parts):
            continue
        text = path.read_text()
        for token in FORBIDDEN:
            if re.search(rf"\b{re.escape(token)}\b", text):
                violations.append(f"{path}: contains {token}")
if violations:
    print("\n".join(violations))
    sys.exit(1)
print("genericity check passed")
