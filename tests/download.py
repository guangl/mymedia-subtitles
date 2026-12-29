"""Call the debug service against a loopback subtitle source and translator."""
import json
import os
import signal
import socket
import subprocess
import sys
import threading
from contextlib import ExitStack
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
        if self.path == "/chat/completions":
            assert self.headers["authorization"] == "Bearer fixture"
            request = json.loads(json.loads(body)["messages"][1]["content"])
            assert request["subtitle"] and request["texts"]["0"] in SOURCE
            assert "Episode" not in body.decode()
            self.server.calls += 1
            if self.server.calls in (1, 2):
                self.send_error(503)
                return
            if self.server.calls == 3:
                assert "drafts" not in request
                result = {"0": "我们能看见月亮了。"}
            elif self.server.calls == 4:
                assert request["drafts"] == {"0": "我们能看见月亮了。"}
                result = {"0": "我们终于能看到月亮了。"}
            else:
                self.send_error(401)
                return
            self.send({"choices":[{"message":{"content":json.dumps(result)}}]})
            return
        assert self.path == "/mymedia.translation.v1.TranslationService/Translate"
        assert self.headers["authorization"] == "Bearer only-translator"
        request = json.loads(body)
        assert request == {"targetLanguage":"zh","subtitle":True,"retries":2,
                           "texts":["We are finally going to see the moon. It took us a very long time to get here."]}, request
        self.server.calls += 1
        self.send({"translations":["我们终于能看到月亮了。"] if self.server.calls == 1 else []})


def check(binary, translator=None):
    with ExitStack() as processes, TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1",0),Site) as fixture:
        fixture.calls = 0
        threading.Thread(target=fixture.serve_forever, daemon=True).start()
        env = dict(os.environ, MYMEDIA_TEST_SHOOTER_PORT=str(fixture.server_port),
                   MYMEDIA_SUBTITLES_OUTPUT_DIR=tmp, MYMEDIA_SUBTITLES_OUTPUT_TOKEN="output-token",
                   MYMEDIA_TRANSLATION_URL=f"http://127.0.0.1:{fixture.server_port}",
                   MYMEDIA_TRANSLATION_TOKEN="only-translator", MYMEDIA_OPENSUBTITLES_API_KEY="")
        if translator:
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                port = sock.getsockname()[1]
            address = f"127.0.0.1:{port}"
            env["MYMEDIA_TRANSLATION_URL"] = "http://" + address
            model = processes.enter_context(subprocess.Popen([translator], env=dict(
                env, MYMEDIA_BIND=address, MYMEDIA_DEEPSEEK_API_KEY="fixture-model",
                MYMEDIA_DEEPSEEK_TEST_PORT=str(fixture.server_port))))
            processes.callback(model.terminate)
        proc = subprocess.Popen([binary,"serve","127.0.0.1:0"],stderr=subprocess.PIPE,env=env,text=True)
        try:
            endpoint = proc.stderr.readline().strip() + "/mymedia.subtitles.v1.SubtitlesService/Lookup"
            def call(name, token="output-token", expected=200):
                payload = {"shooterHash":";".join(["1"*32]*4),"language":"zh-CN","duration":10,
                           "translate":name is not None,"allowForeign":name is None,"destination":name or "","retries":2}
                req = Request(endpoint,json.dumps(payload).encode(),{"Authorization":"Bearer "+token,
                    "Content-Type":"application/json","Connect-Protocol-Version":"1"})
                try:
                    with build_opener(ProxyHandler({})).open(req,timeout=18) as response:
                        assert expected == 200
                        return json.load(response)
                except HTTPError as exc:
                    assert exc.code == expected, (exc.code,exc.read())
            name = "Episode.zh.srt"
            assert not call(None).get("translated")
            call("","wrong",401)
            call("../outside.srt",expected=400)
            call(name,expected=400)
            reply = call("")
            assert not reply.get("written") and reply["translated"], reply
            text = reply["candidates"][0]["srt"]
            assert "我们终于能看到月亮了。" in text and "00:00:01,000 --> 00:00:03,000" in text
            call("",expected=503 if translator else 500)
            assert list(Path(tmp).iterdir()) == [] and fixture.calls == (5 if translator else 2)
        finally:
            proc.send_signal(signal.SIGINT)
            proc.wait(timeout=8)
            fixture.shutdown()


if __name__ == "__main__":
    check(*sys.argv[1:])
    print("Lookup, translation, authorization and stateless output passed")
