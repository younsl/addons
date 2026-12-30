# site

Served at https://younsl.github.io/addons/ with [Zensical](https://github.com/zensical/zensical) and GitHub Pages. A push to main that touches a Markdown file, a doc asset, a component version, or this directory redeploys it.

## Docs

The pages are the README, `docs/`, chart README, and changelog of every component under `box/`, except the skills. build.py copies them into a staging tree, points links to files outside the site at GitHub, re-indents lists for Python-Markdown, and generates the navigation. It also prints the current app and chart version, read from Cargo.toml and Chart.yaml, under the title of every component page. zensical.toml holds everything else and enables only extensions that match how GitHub renders the same file. minimal.css reduces the theme to black and white. A new Markdown file appears once git tracks it, with no list to edit. The build fails on a broken internal link or anchor.

## Resume

Served at https://younsl.github.io/addons/resume/. Edit resume/index.html, then run make pdf to regenerate resume/resume.pdf, which the page offers as a download. The pre-commit hook does this on every commit that touches resume/index.html.

## Local preview

Needs [uv](https://github.com/astral-sh/uv), which installs the locked Zensical version.

```bash
make -C site serve
```
