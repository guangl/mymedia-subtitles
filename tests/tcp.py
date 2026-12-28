"""Exercise the shipped executable over stdin, local files and loopback HTTP."""
import json
import signal
import subprocess
import sys
from urllib.error import HTTPError
from urllib.request import Request, urlopen

BINARY = sys.argv[1]
APP = "subtitles"


def api(good, bad):
    expected = json.loads(subprocess.check_output([BINARY], input=json.dumps(good), text=True, timeout=15))
    proc = subprocess.Popen([BINARY, "serve", "127.0.0.1:0"], stderr=subprocess.PIPE, text=True)
    try:
        address = proc.stderr.readline().strip()
        assert address.startswith("http://127.0.0.1:"), address
        endpoint = address + "/v1/" + APP

        def send(payload):
            request = Request(endpoint, json.dumps(payload).encode(), {"Content-Type": "application/json"})
            with urlopen(request, timeout=8) as response:
                return json.load(response)

        assert send(good) == expected
        print("http-parity")
        try:
            send(bad)
        except HTTPError as error:
            assert error.code == 422 and json.load(error)["error"]
        else:
            raise AssertionError("invalid request accepted")
        assert send(good) == expected
        print("http-reject-and-recover")
    finally:
        if proc.poll() is None:
            proc.send_signal(signal.SIGINT)
            assert proc.wait(timeout=10) == 0
    print("graceful-stop")

if not __debug__:
    raise RuntimeError("assertions required")
api({'srt': '1\n00:00:01,000 --> 00:00:02,000\nHello', 'duration': 4}, {'srt': 'x', 'duration': 4})
