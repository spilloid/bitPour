"""Check paths exactly as resolved below the GitHub Pages project base."""
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urljoin,urlsplit
base="https://spilloid.github.io/bitPour/"
class Check(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids=set()
        self.links=[]
    def handle_starttag(self,tag,attrs):
        attr=dict(attrs)
        if "id" in attr:
            assert attr["id"] not in self.ids,attr["id"]
            self.ids.add(attr["id"])
        for key in ("href","src"):
            if key in attr:self.links.append(attr[key])
p=Check()
p.feed(Path("site/index.html").read_text(encoding="utf-8"))
# Public package links must work directly even without JavaScript or API access.
prefix="https://github.com/spilloid/bitPour/releases/download/v"
downloads=[link[len(prefix):] for link in p.links if link.startswith(prefix)]
assert len(downloads)==6
version=downloads[0].split("/")[0]
expected={f"{version}/bitPour-{version}-{suffix}" for suffix in (
    "Darwin-arm64.tar.gz","Darwin-x86_64.tar.gz","Linux-x86_64.deb",
    "Linux-x86_64.tar.gz","Windows-amd64.zip")}
assert set(downloads)==expected|{f"{version}/SHA256SUMS"}
for link in p.links:
    url=urlsplit(urljoin(base,link))
    if url.netloc=="github.com":continue
    assert url.path.startswith("/bitPour/") and url.netloc=="spilloid.github.io",link
    assert (Path("site")/(url.path[9:] or "index.html")).is_file(),link
    if url.fragment:assert url.fragment in p.ids,link
print("PASS",len(p.links),"links and assets at",base)
