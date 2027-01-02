"""Check paths exactly as resolved below the GitHub Pages project base."""
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urljoin,urlsplit
import tomllib
base="https://spilloid.github.io/bitPour/"
class Check(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids=set()
        self.links=[]
        self.canonical=[]
        self.preview={}
    def handle_starttag(self,tag,attrs):
        attr=dict(attrs)
        if tag == "link" and attr.get("rel") == "canonical":
            self.canonical.append(attr.get("href"))
        if tag == "meta" and attr.get("property", "").startswith("og:"):
            key = attr["property"]
            assert key not in self.preview, key
            self.preview[key] = attr["content"].strip()
        if "id" in attr:
            assert attr["id"] not in self.ids,attr["id"]
            self.ids.add(attr["id"])
        for key in ("href","src"):
            if key in attr:self.links.append(attr[key])
p=Check()
p.feed(Path("site/index.html").read_text(encoding="utf-8"))
assert p.canonical == [base], f"Expected one canonical at {base}"
assert p.preview.get("og:url") == base
for field in ("og:title", "og:description", "og:image", "og:image:alt"):
    assert p.preview.get(field), field
image = p.preview["og:image"]
assert image.startswith(base) and image.endswith(".png"), image
p.links.append(image)
assert "#windows-usb" in p.links
# Public package links must work directly even without JavaScript or API access.
prefix="https://github.com/spilloid/bitPour/releases/download/v"
downloads=[link[len(prefix):] for link in p.links if link.startswith(prefix)]
assert len(downloads)==6
version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
project = "https://github.com/spilloid/bitPour"
for target in (f"releases/tag/v{version}", f"blob/v{version}/README.md", f"blob/v{version}/docs/windows-usb.md"):
    assert f"{project}/{target}" in p.links, target
expected={f"{version}/bitPour-{version}-{suffix}" for suffix in (
    "Darwin-arm64.tar.gz","Darwin-x86_64.tar.gz","Linux-x86_64.deb",
    "Linux-x86_64.tar.gz","Windows-amd64.zip")}
assert set(downloads)==expected|{f"{version}/SHA256SUMS"}
for link in p.links:
    url=urlsplit(urljoin(base,link))
    if url.netloc=="github.com":
        assert link.startswith(project + "/") or link == project, link
        continue
    assert url.path.startswith("/bitPour/") and url.netloc=="spilloid.github.io",link
    assert (Path("site")/(url.path.removeprefix("/bitPour/") or "index.html")).is_file(),link
    if url.fragment:assert url.fragment in p.ids,link
print("PASS",len(p.links),"links and assets at",base)
