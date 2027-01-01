---
name: diagram
description: Draw architecture diagrams, workflow diagrams, infographics, chart images, and slide decks in the user's black minimal style, and publish them as images that render on code hosts and wikis.
when_to_use: Any picture for a doc, MR, wiki page, guide, report, or deck, e.g. "아키텍처 다이어그램", "인포그래픽", "워크플로우 그림", "차트 이미지", "장표 작성", "발표 자료", "SVG로 그려줘". Not for Grafana dashboards or alert panels (use promql-generator), charts inside an app UI (use web-ui), or document prose (use writing-style).
argument-hint: "[message or doc path]"
license: Apache-2.0
compatibility: headless Chrome or rsvg-convert for PNG rendering, Marp CLI for markdown decks
metadata:
  version: "1.3.0"
  category: generator
  related: writing-style web-ui git-ship
allowed-tools: Bash(rsvg-convert *) Bash(grep *) Bash(file *) Read Write Edit Grep Glob
user-invocable: true
disable-model-invocation: false
---

# Diagrams, Infographics, Decks

## Output Requirements

### Message

- One message per image. The title is the message as a sentence ("The PVC only raises its request, the CSI driver does the resize"), not a topic name
- Different kinds of information (comparison, step flow, state values, settings) go on separate images
- Workflow diagrams carry only the core steps: one row of four to six numbered cards, a title and one short line each, at most one footer line. Versions, model names, and results stay in the body text
- Every number on an image is measured for the stated window, never reused from an earlier report

### Style

- Hand-written SVG. No Mermaid or other diagram-as-code renderers
- Black background with a faint grid, cards `#0a0a0a` with a 1px `#2e2e2e` border, monospace eyebrow labels, numbered badges
- One accent color (`#3291ff`), red only for failure or regression. Charts use white for current or improved and gray `#4d4d4d` for previous or baseline, 2px lines, thin grid, and secondary series as gray dashed lines with direct labels. No decoration
- A small category badge in the top right corner of every image (for example `Infrastructure`)
- System architecture flows left to right in traffic order, and the order inside each card follows the same direction
- An EKS cluster is always drawn as a labeled cluster boundary, and every workload inside it sits in a labeled namespace boundary. Only cluster-scoped resources sit directly in the cluster boundary
- Arrows never pass through a box other than their own ends. Align boxes in rows and columns so arrows run straight, and spread several exits from one side along that side
- Open source projects get their official logo as an embedded data URI from the project's or foundation's artwork repo. A logo invisible on black uses the project's secondary brand color
- Every AWS component in an image carries its official AWS Architecture Icon, no exceptions: services, buckets, functions, rules, alarms, IAM policies, and event sources, including a service that is only named inside a card. Details are in [AWS Icons](#aws-icons)
- Text inside images follows writing-style, and the same characters are banned there as in prose

### Size and Export

- Canvas 1200px wide for wiki pages with body text at least 17px, rendered to PNG at 2x and displayed at width 760
- The SVG source of an image embedded in a repo doc is kept next to that doc (`docs/**/assets/*.svg`) as the source of truth. An image made for an MR or PR body has no doc, so its SVG and PNG stay outside the repo

### Publishing

- Every destination embeds the PNG, since code hosts and wikis can serve an SVG as a download or fail to draw it. Alt text is the title sentence
- Never write a separate source line or caption for an image (`Diagram source: [x.svg](...)`, `Source: ...`), in any document and in any wording. Where the SVG goes depends on the destination:

| Destination | SVG | Image |
|-------------|-----|-------|
| Markdown in a repo | Next to the PNG | Wrapped in a link to the SVG: `[![<title>](assets/x.png)](assets/x.svg)`, or `<a href="assets/x.svg"><img src="assets/x.png" alt="<title>" width="760"></a>` when it needs a width or centering |
| Confluence | Attached to the same page under the same base name, never mentioned in the body | No link, so a click opens the full size preview |
| MR or PR body | Not published | No link |

- Confluence images are attachments placed in storage format inside a centered paragraph with an explicit width, never external image links or a URL to a repo. The attached SVG is the only source a later editor has, so a changed diagram uploads both files again
- Upload tools that refuse paths outside the project get a temporary copy inside the project, deleted right after upload
- Re-uploading under the same file name can fail or keep the old image. Upload under a new name, PNG and SVG alike, and update the reference

## AWS Icons

- Source is only the latest package from the [AWS Architecture Icons](https://aws.amazon.com/architecture/icons/) page. No third-party icon packs, redrawn, recolored, or cropped icons
- Service icons (`Architecture-Service-Icons_*/**/48/Arch_*_48.svg`) mark components. Group icons (`Architecture-Group-Icons_*`) mark account, region, VPC, and subnet boundaries, in the `_Dark` variant where one exists
- Icons are embedded in the SVG as data URIs, at least 32px on a 1200px canvas, in the same corner of every card, with the service name as text next to them
- A card that covers several AWS services shows one icon per service
- A component without its own icon uses the icon of the service it belongs to (an EventBridge rule uses EventBridge, a bucket policy uses IAM)
- Self-managed software on AWS keeps its own official logo, and only the AWS service that hosts it gets the AWS icon

## Terraform PR Diagrams

- The image shows the changed resources inside the infrastructure they connect to, not the code layout, so traffic and dependency direction stay readable
- Resources the change creates or modifies get the accent border, removed resources a dashed gray border with a `removed` eyebrow, and untouched context the default card
- Each changed group sits in a dashed accent boundary labeled with its Terraform root module or Terragrunt unit path (`<env>/<service>/<resource>`), so every highlighted box maps to a directory in the diff
- One footer line states the legend (accent for this change, dashed for removed)
- The SVG and PNG are never committed, not on the PR branch and not under `docs/`. The PNG goes into the body as an uploaded attachment (GitLab project uploads API). Where the host has no upload API (GitHub), the local PNG path is handed to the user to drag into the body

## Slides

- A deck lives in the repo that owns the topic, as one file under its docs slides directory (self-contained HTML with inline CSS, JS, and SVG, or Marp markdown), never in a hosted artifact. The directory's index lists it
- Pure black background, one image and one caption line per slide, and the slide number as current and total only
- Every slide's claim is backed by a number: count, ratio, time, cost, or lines of code
- Abstraction matches the audience. Leadership decks use general terms (metadata store, not the database product) and drop implementation detail
- No CDN references. Assets by relative path
- Public decks carry no internal hostnames, ticket keys, account IDs, repo names, or people, registry and repo URLs shown on slides included

## Validation

- The writing-style character check returns nothing on the SVG text
- The PNG is twice the SVG width (`file <png>`)
- A repo doc embeds the PNG wrapped in a link to its SVG, and `grep -rniE '(diagram|image|figure|svg) source' --include='*.md' <docs>` finds no source line. A Confluence page lists the PNG and the SVG under one base name in its attachments, and its storage body holds no link around the image and no source line. For an MR or PR image, `git status --short` and the branch diff show no diagram file
- Each image has exactly one title sentence
- Every AWS service named in the SVG text has a matching embedded icon, checked by listing both
- A Terraform PR diagram labels every accent boundary with a unit or module path that exists in the diff
