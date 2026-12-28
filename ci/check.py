"""Fail on missing production files, missing branch instrumentation or any missed count."""
import json
import re
from pathlib import Path

expected = {path.resolve() for root in ("src", "core/src") for path in Path(root).rglob("*.rs")}
expected.add(Path("build.rs").resolve())
report, = json.loads(Path("coverage/results.json").read_text())["data"]
actual = {Path(f["filename"]).resolve() for f in report["files"]}
if expected != actual:
    raise SystemExit(f"Coverage file mismatch: {actual ^ expected}")
for metric in ("lines", "functions", "branches"):
    total = report["totals"][metric]
    counts = [source["summary"][metric] for source in report["files"]]
    for key in ("covered", "count"):
        if total[key] != sum(row[key] for row in counts):
            raise SystemExit(f"{metric} summary mismatch")
    if any(not 0 <= row["covered"] <= row["count"] for row in counts):
        raise SystemExit(f"Invalid {metric} counters")
    print(f"{metric}: {total['covered']}/{total['count']}")
    if not total["count"] or total["count"] != total["covered"]:
        for source in report["files"]:
            counts = source["summary"][metric]
            if counts["count"] != counts["covered"]:
                print(source["filename"], counts)
        raise SystemExit(f"{metric} must reach 100%")

cases = Path("tests/rust-cases.txt").read_text().splitlines()
passed = re.findall(r"^test (\S+) \.\.\. ok$", Path("coverage/tests.log").read_text(), re.M)
if not cases or sorted(cases) != sorted(passed):
    raise SystemExit(f"Rust case mismatch: {set(cases) ^ set(passed)}")
print(f"Rust cases: {len(passed)}/{len(cases)}")
