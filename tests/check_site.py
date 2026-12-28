"""Validate the public guide against the release manifest before deployment."""
import json
import tomllib
from html.parser import HTMLParser
from pathlib import Path


class Guide(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids = set()
        self.links = []
        self.text = []

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if key == "id":
                assert value not in self.ids, value
                self.ids.add(value)
            if key in ("href", "src"):
                self.links.append(value)

    def handle_data(self, data):
        self.text.append(data)


manifest = tomllib.loads(Path("Cargo.toml").read_text())
package = manifest["package"]
version = manifest["workspace"].get("package", package)["version"]
guide = Guide()
guide.feed(Path("docs/index.html").read_text())
guide.close()
text = "".join(guide.text)
assert {"start", "install", "api", "errors", "release"} <= guide.ids
assert f"ghcr.io/guangl/{package['name']}:v{version}" in text
for link in guide.links:
    if link.startswith("#"):
        assert link[1:] in guide.ids, link
    elif not link.startswith("https://"):
        assert link in ("style.css", "site.js", "openapi.json"), link
        assert (Path(link) if link == "openapi.json" else Path("docs", link)).is_file()
if Path("openapi.json").exists():
    spec = json.loads(Path("openapi.json").read_text())
    assert "openapi.json" in guide.links and spec["info"]["version"] == version
    for path, methods in spec["paths"].items():
        assert spec["servers"][0]["url"] + path in text
        example = methods["post"]["requestBody"]["content"]["application/json"]["example"]
        assert json.dumps(example, ensure_ascii=False) in text, path
