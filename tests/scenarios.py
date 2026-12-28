"""Exercise the shipped executable over stdin, local files and CLI errors."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

BINARY = sys.argv[1]
APP = "subtitles"
completed = set()


def passed(name):
    if name in completed:
        raise ValueError(name)
    completed.add(name)


def run(*args, data=None, reject=False, env=None):
    result = subprocess.run([BINARY, *args], input=json.dumps(data), capture_output=True,
                            text=True, timeout=15, env=env)
    if reject:
        assert result.returncode == 1 and "Error:" in result.stderr, result
        return result.stderr
    assert result.returncode == 0, result
    return json.loads(result.stdout)


def json_contract(good, bad):
    expected = run(data=good)
    passed("stdin-json")
    run(data={}, reject=True)
    passed("invalid-request")
    run(data=bad, reject=True)
    passed("invalid-payload")
    run("serve", "127.0.0.1:invalid", reject=True)
    passed("invalid-bind")
    return expected


def exercise(root):
    srt = "1\n00:00:01,000 --> 00:00:02,000\n中文"
    good = {"srt": srt, "duration": 4}
    assert json_contract(good, dict(good, offset_ms=-1001)) == {"count": 1, "srt": srt+"\n\n"}
    passed("normalize-srt")
    path = root / "input.srt"
    path.write_text(srt)
    for offset, timestamp in [("250", "01,250"), ("-500", "00,500")]:
        assert run(path, "4", offset)["srt"].startswith("1\n00:00:"+timestamp)
    assert path.read_text() == srt
    passed("signed-shift-no-overwrite")
    run(path, "1", "0", reject=True)
    run(path, "4", str(2**63-1), reject=True)
    passed("reject-out-of-range")
    run(path, reject=True)
    run(path, "bad", "0", reject=True)
    passed("invalid-arguments")
    audio = root / "sample.pcm"
    path.write_text("\n\n".join(
        f"{i}\n00:00:0{t},000 --> 00:00:0{t+1},000\nline"
        for i, t in enumerate((1, 3, 8), 1)))
    raw = bytearray(16000 * 15)
    audio.write_bytes(raw)
    assert run("align", path, audio)["offset_ms"] == 0
    passed("silence-preserves-timing")
    for t in (2, 4, 9):
        raw[t*16000:(t+1)*16000] = bytes([30])*16000
    audio.write_bytes(raw)
    result = run("align", path, audio)
    assert result["offset_ms"] == 1000 and "00:00:10,000" in result["srt"]
    passed("align-pcm")
    for data in [b"", b"x"]:
        audio.write_bytes(data)
        run("align", path, audio, reject=True)
    passed("reject-invalid-pcm")
    path.write_bytes(b"\xff")
    run(path, "3", "0", reject=True)
    run(data=dict(good, srt="invalid"), reject=True)
    passed("reject-broken-srt")

if not __debug__:
    raise RuntimeError("assertions required")
with tempfile.TemporaryDirectory() as directory:
    exercise(Path(directory))
required = set(Path("tests/scenarios.txt").read_text().splitlines())
if not required or completed != required:
    raise SystemExit(f"scenario mismatch: {completed ^ required}")
print(f"{APP}: {len(completed)}/{len(required)} scenarios passed")
