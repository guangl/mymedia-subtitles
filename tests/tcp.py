"""Exercise the shipped CLI and both encodings of its unary Connect methods."""
import json
import os
import signal
import struct
import subprocess
import sys
from urllib.error import HTTPError
from urllib.request import Request, urlopen

BINARY = sys.argv[1]
METHOD = "/mymedia.subtitles.v1.SubtitlesService/Render"


def call(endpoint, body, content_type="application/json"):
    request = Request(endpoint, body, {
        "Content-Type": content_type,
        "Connect-Protocol-Version": "1",
    })
    with urlopen(request, timeout=8) as response:
        assert response.headers.get_content_type() == content_type
        return response.read()


def api(good, bad):
    payload = json.dumps(good)
    expected = json.loads(subprocess.check_output([BINARY], input=payload, text=True, timeout=15))
    proc = subprocess.Popen([BINARY, "serve", "127.0.0.1:0"], stderr=subprocess.PIPE, text=True,
                            env=dict(os.environ, MYMEDIA_OPENSUBTITLES_API_KEY=""))
    try:
        address = proc.stderr.readline().strip()
        assert address.startswith("http://127.0.0.1:"), address
        endpoint = address + METHOD
        assert json.loads(call(endpoint, payload.encode())) == expected

        # Duration 4.0 and a structured Cue from 1000 to 2000 milliseconds.
        cue = b"\x08\xe8\x07\x10\xd0\x0f\x1a\x05Hello"
        binary = b"\x11" + struct.pack("<d", 4.0) + b"\x22" + bytes([len(cue)]) + cue
        text = expected["srt"].encode()
        assert call(endpoint, binary, "application/proto") == b"\x0a" + bytes([len(text)]) + text + b"\x10\x01"
        print("render-encoding-parity")

        lookup = address + "/mymedia.subtitles.v1.SubtitlesService/Lookup"
        # Valid fingerprint without a server API key must not access a provider.
        query = b"\x0a\x100123456789abcdef\x18\x80\x80\x08\x22\x02en\x31" + struct.pack("<d", 4.0)
        assert not call(lookup, query, "application/proto")
        try:
            call(lookup, b'{"opensubtitlesHash":"file.mkv","duration":4,"language":"en"}')
        except HTTPError as error:
            assert error.code == 400 and json.load(error)["code"] == "invalid_argument"
        else:
            raise AssertionError("non-fingerprint lookup accepted")
        print("lookup-disabled-and-invalid")

        try:
            call(endpoint, json.dumps(bad).encode())
        except HTTPError as error:
            assert error.code == 400 and json.load(error)["code"] == "invalid_argument"
        else:
            raise AssertionError("invalid request accepted")
        try:
            call(address + "/v1/subtitles", payload.encode())
        except HTTPError as error:
            assert error.code == 404
        else:
            raise AssertionError("legacy route is still live")
        assert json.loads(call(endpoint, payload.encode())) == expected
        print("render-reject-and-recover")
    finally:
        if proc.poll() is None:
            proc.send_signal(signal.SIGINT)
            assert proc.wait(timeout=10) == 0
    print("graceful-stop")


if not __debug__:
    raise RuntimeError("assertions required")
api({'srt': '1\n00:00:01,000 --> 00:00:02,000\nHello', 'duration': 4}, {'srt': 'x', 'duration': 4})
