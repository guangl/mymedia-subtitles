"""Call the debug service against a loopback subtitle source and reject peer calls."""
import json
import os
import signal
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from tempfile import TemporaryDirectory
from urllib.error import HTTPError
from urllib.request import ProxyHandler, Request, build_opener

SOURCE = "1\n00:00:01,000 --> 00:00:03,000\nWe are finally going to see the moon. It took us a very long time to get here.\n\n"
LINK = "https://www.shooter.cn/api/subapi.php?fetch=" + "a"*32 + "&nonce=" + "1"*16


class Site(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send(self, data):
        body = data if isinstance(data, bytes) else json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        assert self.path.startswith("/shooter?fetch=")
        self.send(SOURCE.encode())

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        if self.path == "/shooter":
            assert b"pathinfo=video.mkv" in body and b"Episode" not in body
            self.send([{"Delay":0,"Files":[{"Link":LINK,"Ext":"srt"}]}] if b"lang=eng" in body else [])
            return
        self.server.calls += 1
        self.send_error(500)


def check(binary):
    with TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1",0),Site) as fixture:
        fixture.calls = 0
        threading.Thread(target=fixture.serve_forever, daemon=True).start()
        env = dict(os.environ, MYMEDIA_TEST_SHOOTER_PORT=str(fixture.server_port),
                   MYMEDIA_SUBTITLES_OUTPUT_DIR=tmp, MYMEDIA_SUBTITLES_OUTPUT_TOKEN="output-token",
                   MYMEDIA_TRANSLATION_URL=f"http://127.0.0.1:{fixture.server_port}",
                   MYMEDIA_TRANSLATION_TOKEN="only-translator", MYMEDIA_OPENSUBTITLES_API_KEY="")
        proc = subprocess.Popen([binary,"serve","127.0.0.1:0"],stderr=subprocess.PIPE,env=env,text=True)
        try:
            endpoint = proc.stderr.readline().strip() + "/mymedia.subtitles.v1.SubtitlesService/Lookup"
            def call(expected=200, **fields):
                payload = {"shooterHash":";".join(["1"*32]*4),"language":"zh-CN","duration":10,
                           "allowForeign":True, **fields}
                req = Request(endpoint,json.dumps(payload).encode(),{"Authorization":"Bearer output-token",
                    "Content-Type":"application/json","Connect-Protocol-Version":"1"})
                try:
                    with build_opener(ProxyHandler({})).open(req,timeout=18) as response:
                        assert expected == 200
                        return json.load(response)
                except HTTPError as exc:
                    assert exc.code == expected, (exc.code,exc.read())
            reply = call()
            assert not reply.get("translated") and not reply.get("written")
            track = reply["candidates"][0]
            assert not track.get("matched") and "see the moon" in track["srt"]
            call(400, translate=True)
            call(400, retries=2)
            call(400, destination="../outside.srt")
            call(400, destination="Episode.zh.srt")
            assert list(Path(tmp).iterdir()) == [] and fixture.calls == 0
        finally:
            proc.send_signal(signal.SIGINT)
            proc.wait(timeout=8)
            fixture.shutdown()


if __name__ == "__main__":
    check(*sys.argv[1:])
    print("Lookup returns untranslated candidates and rejects side effects")
