import json, re, sys
from pathlib import Path

if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
ROOT = Path(__file__).resolve().parents[2]
keys = {}
# rustfmt may wrap a long call as `tr!(\n    "…"\n)`; allow whitespace
# between the macro call and its literal, matching the Rust-side scanner.
pattern = re.compile(r'tr!\(\s*"((?:[^"\\]|\\.)*)"\s*\)')
for directory in [ROOT / "crates" / "cuter-ui" / "src", ROOT / "crates" / "cuter-app" / "src"]:
    for path in sorted(directory.glob("*.rs")):
        if path.name == "i18n.rs":
            continue
        for match in pattern.finditer(path.read_text(encoding="utf-8")):
            keys.setdefault(match.group(1), []).append(path.name)
if not keys:
    print("ERROR: no tr! literals were extracted; refusing to write an empty key list", file=sys.stderr)
    raise SystemExit(1)
print("keys:", len(keys))
(ROOT / "target").mkdir(parents=True, exist_ok=True)
Path(ROOT / "target" / "i18n-keys.json").write_text(json.dumps(sorted(keys), ensure_ascii=False, indent=1), encoding="utf-8")
for k in sorted(keys)[:8]:
    print(" ", k, "->", keys[k][0])
