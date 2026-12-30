#!/usr/bin/env python3
"""Stage the repository docs as a Zensical project, build it, and check the rendered site."""

import hashlib
import json
import re
import shutil
import subprocess
import sys
import tomllib
from html.parser import HTMLParser
from pathlib import Path
from posixpath import dirname, join, normpath, relpath
from urllib.parse import unquote, urlsplit

SITE = Path(__file__).resolve().parent
ROOT = SITE.parent
BUILD = SITE / "build"
SRC = BUILD / "src"
HTML = BUILD / "html"
GITHUB = "https://github.com/younsl/addons"
SKIPPED_NAMES = {"AGENTS.md", "CLAUDE.md"}

FENCE = re.compile(r"^\s*(?:>\s*)*(`{3,}|~{3,})")
CODE_SPAN = re.compile(r"((?<!`)(`+)(?!`).+?(?<!`)\2(?!`))")
MD_LINK = re.compile(r"(\]\()([^)\s]+)((?:\s+\"[^\"]*\")?\))")
HTML_LINK = re.compile(r"(\b(?:src|href|srcset)=\")([^\"]+)(\")")
LIST_ITEM = re.compile(r"^( *)([-*+]|\d+[.)])( +)(?=\S)")
HEADING = re.compile(r"^# +(.+?)\s*$", re.M)
GROUPS = {"box/addons/charts", "box/addons/containers"}
COMPONENT = re.compile(r"box/(?:addons/charts|addons/containers|addons|cli)/(?!(?:charts|containers)/)[^/]+(?=/)")
CHART_VERSION = re.compile(r"^version: *[\"']?([^\"'\s]+)", re.M)


def tracked_files():
    out = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True, text=True).stdout
    return [f for f in out.split("\0") if f and (ROOT / f).is_file()]


def is_page(path):
    if path == "README.md":
        return True
    return (
        path.startswith("box/")
        and not path.startswith("box/skills/")
        and path.endswith(".md")
        and "/docs/assets/" not in path
        and Path(path).name not in SKIPPED_NAMES
    )


def indent_lists(text):
    """Python-Markdown nests list content by 4 spaces per level, GitHub by the marker width."""
    lines, levels, fence, fence_shift, previous, nested, block = [], [], None, 0, "", False, False
    for line in text.splitlines(keepends=True):
        width = len(line) - len(line.lstrip(" "))
        mark = FENCE.match(line)
        if fence:
            lines.append(" " * fence_shift + line if line.strip() else line)
            if mark and mark[1].startswith(fence):
                fence = None
            previous = line
            continue
        if not line.strip():
            lines.append(line)
            previous = line
            continue
        item = LIST_ITEM.match(line)
        lazy = bool(levels and previous.strip() and not item and not mark and width < levels[-1])
        if not lazy:
            while levels and width < levels[-1]:
                levels.pop()
        depth = len(levels)
        base = levels[-1] if levels else 0
        if item and previous.strip() and (block or not nested):
            lines.append("\n")
        block = bool(not item and depth and (block or not previous.strip()))
        if mark:
            fence, fence_shift = mark[1], 4 * depth - base
        lines.append(" " * (4 * depth + max(width - base, 0)) + line.lstrip(" "))
        if item:
            levels.append(item.end())
        previous, nested = line, bool(levels)
    return "".join(lines)


def staged_name(path):
    return re.sub(r"(^|/)README\.md$", r"\1index.md", path)


def versions(base):
    found = []
    manifest = ROOT / base / "Cargo.toml"
    if manifest.is_file():
        cargo = tomllib.loads(manifest.read_text())
        package = cargo.get("package") or cargo["workspace"]["package"]
        found.append(f"{'CLI' if base.startswith('box/cli/') else 'App'} {package['version']}")
    for chart in (ROOT / base / "Chart.yaml", ROOT / base / "charts" / Path(base).name / "Chart.yaml"):
        if chart.is_file():
            found.append(f"Chart {CHART_VERSION.search(chart.read_text())[1]}")
    return found


def add_versions(page, text):
    component = COMPONENT.match(page)
    found = versions(component[0]) if component else []
    if not found:
        return text
    spans = ", ".join(f"<span>{version}</span>" for version in found)
    note = f'\n\n<p class="component-versions" data-search-exclude>{spans}</p>\n'
    return HEADING.sub(lambda heading: heading[0].rstrip() + note, text, count=1)


def toml(value):
    if isinstance(value, list):
        return "[" + ", ".join(map(toml, value)) + "]"
    if isinstance(value, dict):
        return "{ " + ", ".join(f"{json.dumps(k)} = {toml(v)}" for k, v in value.items()) + " }"
    return json.dumps(value)


class Stager:
    def __init__(self):
        self.files = set(tracked_files())
        self.dirs = {str(p) for f in self.files for p in Path(f).parents}
        self.pages = {f for f in self.files if is_page(f)}
        self.links = {page: [] for page in self.pages}
        self.assets = set()
        self.broken = []

    def resolve(self, page, url, raw_html):
        parts = urlsplit(url)
        if parts.scheme or parts.netloc or not parts.path:
            return url
        target = normpath(join(dirname(page), unquote(parts.path)))
        fragment = f"#{parts.fragment}" if parts.fragment else ""
        if target in self.dirs and normpath(join(target, "README.md")) in self.pages:
            target = normpath(join(target, "README.md"))
        if target in self.pages:
            self.links[page].append(target)
            link = relpath(staged_name(target), dirname(page) or ".")
            return (re.sub(r"\.md$", ".html", link) if raw_html else link) + fragment
        if "/docs/assets/" in f"/{target}" and target in self.files and not target.endswith(".md"):
            self.assets.add(target)
            return url
        if target in self.dirs:
            return f"{GITHUB}/tree/main/{target}{fragment}"
        if target in self.files:
            return f"{GITHUB}/blob/main/{target}{fragment}"
        self.broken.append(f"{page}: {url}")
        return url

    def rewrite(self, page, text):
        def prose(chunk):
            chunk = chunk.replace("\\<", "&lt;").replace("<details>", "<details markdown>")
            chunk = MD_LINK.sub(lambda m: m[1] + self.resolve(page, m[2], False) + m[3], chunk)
            return HTML_LINK.sub(lambda m: m[1] + self.resolve(page, m[2], True) + m[3], chunk)

        lines, fence = [], None
        for line in text.splitlines(keepends=True):
            mark = FENCE.match(line)
            if fence:
                if mark and mark[1].startswith(fence):
                    fence = None
            elif mark:
                fence = mark[1]
            else:
                parts = CODE_SPAN.split(line)
                line = "".join(prose(parts[i]) + "".join(parts[i + 1 : i + 2]) for i in range(0, len(parts), 3))
            lines.append(line)
        return "".join(lines)

    def title(self, page):
        match = HEADING.search((ROOT / page).read_text())
        return re.sub(r"[`\[\]]", "", match[1]) if match else Path(page).stem

    def component_pages(self, base):
        readme = f"{base}/README.md"
        chart = f"{base}/charts/{Path(base).name}/README.md"
        changelog = f"{base}/CHANGELOG.md"
        docs = [p for p in self.pages if p.startswith(f"{base}/docs/")]
        linked = {p: i for i, p in reversed(list(enumerate(self.links[readme])))}
        docs.sort(key=lambda p: (linked.get(p, len(self.links[readme])), p))
        entries = [(Path(base).name, readme)]
        entries += [(self.title(p), p) for p in docs]
        entries += [("Helm chart", chart)] if chart in self.pages else []
        entries += [("Changelog", changelog)] if changelog in self.pages else []
        return entries

    def nav(self):
        listed = {"README.md", "box/README.md"}
        home = [staged_name("README.md"), {"Repository layout": staged_name("box/README.md")}]
        sections = [{"Home": home}]
        for heading, base in (
            ("Addons", "box/addons"),
            ("Containers", "box/addons/containers"),
            ("Helm charts", "box/addons/charts"),
            ("CLI", "box/cli"),
        ):
            items = [staged_name(f"{base}/README.md")]
            listed.add(f"{base}/README.md")
            for page in sorted(self.pages):
                component = dirname(page)
                if page.endswith("/README.md") and dirname(component) == base and component not in GROUPS:
                    (name, readme), *children = self.component_pages(component)
                    listed |= {readme, *(p for _, p in children)}
                    links = [{title: staged_name(p)} for title, p in children]
                    items.append({name: [staged_name(readme), *links] if links else staged_name(readme)})
            sections.append({heading: items})
        if missing := self.pages - listed:
            sys.exit("pages missing from the navigation:\n" + "\n".join(sorted(missing)))
        return sections

    def run(self):
        shutil.rmtree(BUILD, ignore_errors=True)
        for page in sorted(self.pages):
            out = SRC / staged_name(page)
            out.parent.mkdir(parents=True, exist_ok=True)
            text = indent_lists(self.rewrite(page, (ROOT / page).read_text()))
            out.write_text(add_versions(page, text))
        if self.broken:
            sys.exit("broken links:\n" + "\n".join(self.broken))
        for asset in self.assets:
            out = SRC / asset
            out.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / asset, out)
        (SRC / "stylesheets").mkdir()
        css = (SITE / "minimal.css").read_bytes()
        stylesheet = f"stylesheets/minimal.{hashlib.sha256(css).hexdigest()[:8]}.css"
        (SRC / stylesheet).write_bytes(css)
        config = (SITE / "zensical.toml").read_text().replace("stylesheets/minimal.css", stylesheet)
        (BUILD / "zensical.toml").write_text(config.replace("[project]\n", f"[project]\nnav = {toml(self.nav())}\n", 1))
        print(f"staged {len(self.pages)} pages")


class PageLinks(HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids, self.urls = set(), []

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if key in ("id", "name") and value:
                self.ids.add(value)
            elif key in ("href", "src") and value:
                self.urls.append(value)


def check():
    parsed = {}
    for path in HTML.rglob("*.html"):
        parsed[path] = PageLinks()
        parsed[path].feed(path.read_text())
    broken = []
    for path, page in parsed.items():
        if path.name in ("404.html",):
            continue
        for url in page.urls:
            parts = urlsplit(url)
            if parts.scheme or parts.netloc:
                continue
            target = (path.parent / unquote(parts.path)).resolve() if parts.path else path
            target = target / "index.html" if target.is_dir() else target
            fragment = unquote(parts.fragment)
            if not target.is_file() or (fragment and target in parsed and fragment not in parsed[target].ids):
                broken.append(f"{path.relative_to(HTML)}: {url}")
    if broken:
        sys.exit("broken links:\n" + "\n".join(sorted(set(broken))))
    print(f"checked {len(parsed)} pages")


def main():
    Stager().run()
    subprocess.run([sys.executable, "-m", "zensical", "build", "--clean", "--strict"], cwd=BUILD, check=True)
    shutil.copytree(SITE / "resume", HTML / "resume", ignore=shutil.ignore_patterns(".*"))
    check()


if __name__ == "__main__":
    main()
