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
        if "id" in attr:self.ids.add(attr["id"])
        for key in ("href","src"):
            if key in attr:self.links.append(attr[key])
p=Check()
p.feed(Path("site/index.html").read_text(encoding="utf-8"))
for link in p.links:
    url=urlsplit(urljoin(base,link))
    if url.netloc=="github.com":continue
    assert url.path.startswith("/bitPour/") and url.netloc=="spilloid.github.io",link
    assert (Path("site")/(url.path[9:] or "index.html")).is_file(),link
    if url.fragment:assert url.fragment in p.ids,link
print("PASS",len(p.links),"links and assets at",base)
