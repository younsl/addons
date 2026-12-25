#!/usr/bin/env python3
"""Measure how much Amazon API Gateway traffic moved to an in-cluster gateway.

Usage: cutover-report.py [--config FILE] [--hours 48] [--out DIR] [--open]
Reads CloudWatch and a Prometheus-compatible API, writes only to --out.
"""
import argparse
import csv
import json
import os
import re
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime
from html import escape

HOUR = 3600
WEEK = 7 * 86400
QUIET = 100
SMALL = 1000
RECONCILE_LIMIT = 0.05
WEEKDAYS = "월화수목금토일"
OLD, NEW = "#6b6b6b", "#3291ff"


def die(message):
    sys.exit(f"error: {message}")


def load_config(path):
    try:
        with open(path, encoding="utf-8") as handle:
            config = json.load(handle)
    except FileNotFoundError:
        die(f"{path} not found, create it from the Site Values section of SKILL.md")
    except json.JSONDecodeError as error:
        die(f"{path} is not valid JSON: {error}")
    for key in ("aws_profile", "aws_region", "metric_selector", "groups"):
        if not config.get(key):
            die(f"{path} has no {key}")
    seen = set()
    for name, group in config["groups"].items():
        if not group.get("gateways") or not group.get("apis"):
            die(f"group {name} needs gateways and apis")
        for api in group["apis"]:
            if api in seen:
                die(f"API {api} is listed in two groups")
            seen.add(api)
    return config


def aws(config, *args):
    command = ["aws", "--profile", config["aws_profile"], "--region", config["aws_region"], *args, "--output", "json"]
    done = subprocess.run(command, capture_output=True, text=True, timeout=90)
    if done.returncode:
        die(f"aws {args[0]} {args[1]} failed: {done.stderr.strip()}")
    return json.loads(done.stdout)


def api_counts(config, start, end):
    ids = {item["ApiId"]: item["Name"] for item in aws(config, "apigatewayv2", "get-apis")["Items"]}
    ids.update({item["name"]: item["name"] for item in aws(config, "apigateway", "get-rest-apis")["items"]})
    names = set(ids.values())
    missing = [a for g in config["groups"].values() for a in g["apis"] if a not in names]
    if missing:
        die("APIs in the config do not exist: " + ", ".join(sorted(missing)))
    queries = []
    for index, (api_id, name) in enumerate(sorted(ids.items())):
        dimension = "ApiName" if api_id == name else "ApiId"
        metric = {"Namespace": "AWS/ApiGateway", "MetricName": "Count", "Dimensions": [{"Name": dimension, "Value": api_id}]}
        queries.append({"Id": f"q{index}", "Label": name, "MetricStat": {"Metric": metric, "Period": HOUR, "Stat": "Sum"}})
    counts = defaultdict(lambda: defaultdict(float))
    if not queries:
        return counts
    stamp = lambda t: datetime.utcfromtimestamp(t).strftime("%Y-%m-%dT%H:%M:%SZ")
    with tempfile.NamedTemporaryFile("w", suffix=".json") as handle:
        json.dump(queries, handle)
        handle.flush()
        data = aws(config, "cloudwatch", "get-metric-data", "--metric-data-queries", f"file://{handle.name}",
                   "--start-time", stamp(start), "--end-time", stamp(end))
    for result in data["MetricDataResults"]:
        for moment, value in zip(result["Timestamps"], result["Values"]):
            hour = int(datetime.fromisoformat(moment.replace("Z", "+00:00")).timestamp())
            counts[result["Label"]][hour] += value
    return counts


def tls_context():
    for path in (os.environ.get("SSL_CERT_FILE"), "/etc/ssl/cert.pem", "/etc/ssl/certs/ca-certificates.crt"):
        if path and os.path.exists(path):
            return ssl.create_default_context(cafile=path)
    return ssl.create_default_context()


def prom_range(expr, start, end):
    base = os.environ.get("MIMIR_URL") or die("MIMIR_URL is not set")
    headers = {"X-Scope-OrgID": os.environ["LOKI_TENANT"]} if os.environ.get("LOKI_TENANT") else {}
    query = urllib.parse.urlencode({"query": expr, "start": start + HOUR, "end": end, "step": HOUR})
    request = urllib.request.Request(f"{base.rstrip('/')}/prometheus/api/v1/query_range?{query}", headers=headers)
    try:
        with urllib.request.urlopen(request, timeout=90, context=tls_context()) as response:
            body = json.load(response)
    except urllib.error.HTTPError as error:
        die(f"metrics query failed: {error.code} {error.read().decode()[:300]}")
    except urllib.error.URLError as error:
        die(f"metrics query failed: {error.reason}")
    return body["data"]["result"]


def gateway_counts(config, start, end):
    """Requests into each new gateway, and from it to each backend.

    Several mesh proxies can report the same request, so one reporter is kept per series.
    """
    owner = {gw: name for name, g in config["groups"].items() for gw in g["gateways"]}
    backend = {svc: api for g in config["groups"].values() for api, svcs in g["apis"].items() for svc in svcs}
    selector = config["metric_selector"]
    suffix = config.get("variant_suffix", "(-canary)?")
    names = "|".join(re.escape(gw) for gw in owner).replace("\\", "\\\\")
    total = 'sum by (reporter, {by}) (increase(istio_requests_total{{{sel}, {match}}}[1h]))'
    inbound = total.format(by="destination_service_name", sel=selector, match=f'destination_service_name=~"({names}){suffix}"')
    outbound = total.format(by="source_workload, destination_service_name", sel=selector, match=f'source_workload=~"{names}"')
    spans = [(t, min(t + 48 * HOUR, end)) for t in range(start, end, 48 * HOUR)]
    with ThreadPoolExecutor(4) as pool:
        into = [r for part in pool.map(lambda s: prom_range(inbound, *s), spans) for r in part]
        out = [r for part in pool.map(lambda s: prom_range(outbound, *s), spans) for r in part]

    def best_reporter(results, key_of):
        merged = defaultdict(lambda: defaultdict(lambda: defaultdict(float)))
        for result in results:
            key = key_of(result["metric"])
            for moment, value in result["values"]:
                merged[key][result["metric"].get("reporter", "")][int(moment) - HOUR] += float(value)
        return {key: max(series.values(), key=lambda s: sum(s.values())) for key, series in merged.items()}

    strip = lambda service: re.sub(f"{suffix}$", "", service)
    groups, apis, unmapped = defaultdict(lambda: defaultdict(float)), defaultdict(lambda: defaultdict(float)), defaultdict(float)
    for service, series in best_reporter(into, lambda m: m["destination_service_name"]).items():
        for hour, value in series.items():
            groups[owner[strip(service)]][hour] += value
    forwarded = defaultdict(float)
    for (gateway, service), series in best_reporter(out, lambda m: (m["source_workload"], m["destination_service_name"])).items():
        api = backend.get(strip(service))
        for hour, value in series.items():
            forwarded[owner[gateway]] += value
            if api:
                apis[api][hour] += value
            else:
                unmapped[service] += value
    return groups, apis, forwarded, unmapped


def day(moment):
    when = datetime.fromtimestamp(moment)
    return f"{when:%m-%d} ({WEEKDAYS[when.weekday()]})"


def clock(moment):
    return f"{day(moment)} {datetime.fromtimestamp(moment).hour}시"


def rate(old, new):
    return 100 * new / (old + new) if old + new else None


def percent(value):
    return "요청 없음" if value is None else f"{value:.1f}%"


def headline(group):
    """Conversion of the last hour, or since the new gateway started when that hour is too quiet."""
    old, new, hours = group["old"], group["new"], group["hours"]
    if old[-1] + new[-1] >= QUIET:
        return rate(old[-1], new[-1]), f"{datetime.fromtimestamp(hours[-1]).hour}시대 전환율", f"남은 요청 {old[-1]:,.0f}건"
    first = next((i for i, value in enumerate(new) if value >= 1), None)
    if first is None:
        return rate(sum(old), 0), "새 게이트웨이 요청 없음", f"{len(hours)}시간 남은 요청 {sum(old):,.0f}건"
    a, b = sum(old[first:]), sum(new[first:])
    return rate(a, b), f"{clock(hours[first])} 이후", f"누적 {a + b:,.0f}건 기준"


def nice(value):
    if value <= 0:
        return 1
    power = 10 ** (len(str(int(value))) - 1)
    return next(step * power for step in (1, 1.2, 1.5, 2, 3, 4, 5, 6, 8, 10) if step * power >= value)


def short(value):
    return f"{value / 10000:g}만" if value >= 10000 else f"{value:g}"


def draw(groups, title, subtitle, new_name):
    left, right, top, height, gap = 120, 930, 190, 190, 82
    hours = next(iter(groups.values()))["hours"]
    count = len(hours)
    bottom = top + len(groups) * height + (len(groups) - 1) * gap
    total = bottom + 125
    out = []
    x_of = lambda i: left + (right - left) * i / (count - 1)

    def text(x, y, content, size=17, fill="#a1a1a1", anchor="start", weight=400):
        out.append(f'<text x="{x:.1f}" y="{y:.1f}" font-size="{size}" fill="{fill}" text-anchor="{anchor}" font-weight="{weight}">{escape(content)}</text>')

    def line(x1, y1, x2, y2, color, dash=""):
        extra = f' stroke-dasharray="{dash}"' if dash else ""
        out.append(f'<line x1="{x1:.1f}" y1="{y1:.1f}" x2="{x2:.1f}" y2="{y2:.1f}" stroke="{color}"{extra}/>')

    text(40, 58, title, 32, "#ededed", weight=700)
    text(40, 92, subtitle)
    for x, color, label in ((40, OLD, "API Gateway에 남은 요청"), (260, NEW, f"{new_name}로 전환된 요청")):
        out.append(f'<rect x="{x}" y="116" width="16" height="16" rx="3" fill="{color}"/>')
        text(x + 24, 130, label)
    for index, (name, group) in enumerate(groups.items()):
        y0 = top + index * (height + gap)
        base = y0 + height
        old, new = group["old"], group["new"]
        peak = max(a + b for a, b in zip(old, new))
        limit = nice(peak)
        y_of = lambda v: base - height * v / limit
        text(40, y0 - 16, name, 20, "#ededed", weight=700)
        for part in (0, 0.5, 1):
            line(left, y_of(limit * part), right, y_of(limit * part), "#2e2e2e")
            text(left - 12, y_of(limit * part) + 6, short(limit * part), anchor="end")
        for i, hour in enumerate(hours):
            if datetime.fromtimestamp(hour).hour == 0:
                line(x_of(i), y0, x_of(i), base, "#2e2e2e", "3 4")
        if peak < SMALL:
            width = (right - left) / count - 3
            for i in range(count):
                x = min(max(x_of(i) - width / 2, left), right - width)
                low, high = height * old[i] / limit, height * new[i] / limit
                if low:
                    out.append(f'<rect x="{x:.1f}" y="{base - low:.1f}" width="{width:.1f}" height="{low:.1f}" fill="{OLD}"/>')
                if high:
                    out.append(f'<rect x="{x:.1f}" y="{base - low - high - (2 if low > 1 else 0):.1f}" width="{width:.1f}" height="{high:.1f}" fill="{NEW}"/>')
        else:
            lower = " ".join(f"{x_of(i):.1f},{y_of(old[i]):.1f}" for i in range(count))
            upper = " ".join(f"{x_of(i):.1f},{y_of(old[i] + new[i]):.1f}" for i in reversed(range(count)))
            out.append(f'<polygon points="{left},{base} {lower} {right},{base}" fill="{OLD}"/><polygon points="{lower} {upper}" fill="{NEW}"/>')
            out.append(f'<polyline points="{lower}" fill="none" stroke="#000" stroke-width="2"/>')
            free = left
            for i in range(1, count - 1):
                now, before = rate(old[i], new[i]) or 0, rate(old[i - 1], new[i - 1]) or 0
                if abs(now - before) > 15 and old[i] + new[i] >= QUIET:
                    line(x_of(i), y0 - 6, x_of(i), base, "#ededed", "2 4")
                    start = min(x_of(i) - 40, right - 90)
                    if start >= free:
                        text(start, y0 - 12, f"{datetime.fromtimestamp(hours[i]).hour}시 {now:.0f}%", fill="#ededed")
                        free = start + 100
        value, caption, note = headline(group)
        text(right + 30, y0 + 60, "-" if value is None else f"{value:.1f}%", 44, "#ededed", weight=700)
        text(right + 30, y0 + 90, caption)
        text(right + 30, y0 + 116, note)
    step = 12 if count <= 72 else 24
    for i, hour in enumerate(hours):
        at = datetime.fromtimestamp(hour).hour
        if at % step == 0:
            text(x_of(i), bottom + 26, f"{at}시", anchor="middle")
            if at == 0:
                text(x_of(i), bottom + 50, day(hour), anchor="middle")
    text(40, total - 22, f"세로축은 그룹마다 다르다. 자료: CloudWatch(API Gateway), Istio 지표({new_name})", fill="#7d7d7d")
    cursor = f'<line id="c" y1="{top}" y2="{bottom}" stroke="#ededed" visibility="hidden"/>'
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="{total}" viewBox="0 0 1200 {total}" '
            f'font-family="Apple SD Gothic Neo, Pretendard, Noto Sans KR, sans-serif"><rect width="1200" height="{total}" fill="#000"/>'
            + "".join(out) + cursor + "</svg>"), total


PAGE = """<!doctype html><html lang="ko"><meta charset="utf-8"><title>__TITLE__</title><style>
body{margin:0;background:#000;color:#a1a1a1;font:15px "Apple SD Gothic Neo",Pretendard,sans-serif}main{max-width:1200px;margin:24px auto;position:relative}
svg{width:100%;height:auto;display:block}#tip{position:absolute;pointer-events:none;display:none;background:#0a0a0a;border:1px solid #2e2e2e;border-radius:8px;padding:10px 14px;color:#ededed;white-space:nowrap}
#tip td,#tip th{padding:2px 8px;text-align:right;font-weight:400}#tip td:first-child{text-align:left}details{margin:16px 40px}summary{cursor:pointer;color:#ededed}
.w{overflow-x:auto}.d{border-collapse:collapse;margin-top:12px;font-variant-numeric:tabular-nums}.d td,.d th{padding:4px 12px;text-align:right;border-bottom:1px solid #2e2e2e;white-space:nowrap}
</style><main id="m">__SVG__<div id="tip"></div><details><summary>시간별 수치 표</summary><div class="w"><table class="d" id="t"></table></div></details></main><script>
const D=__DATA__,X0=120,X1=930,$=i=>document.getElementById(i),s=document.querySelector('svg'),c=$('c'),p=$('tip'),n=D.rows.length-1,
r=(a,b)=>a+b?(100*b/(a+b)).toFixed(1)+'%':'-',cells=v=>`<td>${v[0].toLocaleString()}</td><td>${v[1].toLocaleString()}</td><td>${r(...v)}</td>`,h='<th>API GW</th><th>'+D.gateway+'</th><th>전환율</th>';
$('t').innerHTML='<tr><th></th>'+D.groups.map(g=>`<th colspan="3">${g}</th>`).join('')+'</tr><tr><th>시각</th>'+D.groups.map(()=>h).join('')+'</tr>'+D.rows.map(o=>`<tr><td>${o.t}</td>${o.v.map(cells).join('')}</tr>`).join('');
const hide=()=>{p.style.display='none';c.setAttribute('visibility','hidden')};
s.addEventListener('mousemove',e=>{const b=s.getBoundingClientRect(),k=1200/b.width,x=(e.clientX-b.left)*k;if(x<X0-10||x>X1+10)return hide();
const i=Math.max(0,Math.min(n,Math.round((x-X0)/(X1-X0)*n))),o=D.rows[i],cx=X0+(X1-X0)*i/n;c.setAttribute('x1',cx);c.setAttribute('x2',cx);c.setAttribute('visibility','visible');
p.innerHTML=`<b>${o.t}</b><table><tr><th></th>${h}</tr>${o.v.map((v,j)=>`<tr><td>${D.groups[j]}</td>${cells(v)}</tr>`).join('')}</table>`;p.style.display='block';
const l=cx/k;p.style.left=(cx>600?l-p.offsetWidth-14:l+14)+'px';p.style.top=(e.clientY-b.top+10)+'px'});s.addEventListener('mouseleave',hide)</script></html>"""


def render_png(svg_path, png_path, height):
    chrome = next((c for c in ("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/usr/bin/google-chrome", "/usr/bin/chromium")
                   if os.path.exists(c)), None)
    if not chrome:
        return False
    if os.path.exists(png_path):
        os.remove(png_path)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) if sys.version_info >= (3, 10) else tempfile.TemporaryDirectory() as profile:
        page = os.path.join(profile, "page.html")
        with open(svg_path, encoding="utf-8") as source, open(page, "w", encoding="utf-8") as target:
            target.write('<!doctype html><meta charset="utf-8"><body style="margin:0;background:#000">' + source.read())
        process = subprocess.Popen([chrome, "--headless", "--disable-gpu", "--no-first-run", f"--user-data-dir={profile}/p", "--hide-scrollbars",
                                    "--force-device-scale-factor=2", f"--window-size=1200,{height}", f"--screenshot={png_path}", f"file://{page}"],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(60):
            if process.poll() is not None or (os.path.exists(png_path) and os.path.getsize(png_path)):
                break
            time.sleep(0.5)
        time.sleep(1)
        process.terminate()
        process.wait(10)
        time.sleep(0.5)
    return os.path.exists(png_path)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--config", default=os.environ.get("GATEWAY_CUTOVER_CONFIG", os.path.expanduser("~/.config/houston/gateway-cutover.json")))
    parser.add_argument("--hours", type=int, default=48)
    parser.add_argument("--end", type=int, help="window end as epoch seconds, default is the last full hour")
    parser.add_argument("--out", default="gateway-cutover")
    parser.add_argument("--open", action="store_true", help="open the page in the local browser")
    args = parser.parse_args()
    if not 2 <= args.hours <= 336:
        die("--hours must be between 2 and 336")
    config = load_config(args.config)
    new_name = config.get("gateway_label", "새 게이트웨이")
    end = (args.end or int(time.time())) // HOUR * HOUR
    start = end - args.hours * HOUR
    with ThreadPoolExecutor(2) as pool:
        old_job = pool.submit(api_counts, config, start - WEEK, end)
        new_job = pool.submit(gateway_counts, config, start - WEEK, end)
        old, (new, new_api, forwarded, unmapped) = old_job.result(), new_job.result()

    hours = list(range(start, end, HOUR))
    groups = {}
    for name, group in config["groups"].items():
        at = lambda t: sum(old[api][t] for api in group["apis"])
        groups[name] = {"hours": hours, "old": [at(t) for t in hours], "new": [new[name][t] for t in hours],
                        "week": sum(at(t - WEEK) + new[name][t - WEEK] for t in hours)}

    os.makedirs(args.out, exist_ok=True)
    base = os.path.join(os.path.abspath(args.out), "")
    a, b = (sum(g[key][-1] for g in groups.values()) for key in ("old", "new"))
    title = f"API Gateway 요청의 {rate(a, b) or 0:.0f}%가 {new_name}로 전환됐다"
    subtitle = f"시간당 요청 수, {clock(start)}부터 {clock(end)}까지. 제목의 비율은 마지막 1시간({datetime.fromtimestamp(hours[-1]).hour}시대) 기준"
    svg, height = draw(groups, title, subtitle, new_name)
    data = {"gateway": new_name, "groups": list(groups), "rows": [{"t": clock(t), "v": [[round(g["old"][i]), round(g["new"][i])] for g in groups.values()]} for i, t in enumerate(hours)]}
    page = PAGE.replace("__TITLE__", escape(title)).replace("__DATA__", json.dumps(data, ensure_ascii=False).replace("<", "\\u003c")).replace("__SVG__", svg)
    for name, content in (("chart.svg", svg), ("chart.html", page)):
        with open(base + name, "w", encoding="utf-8") as handle:
            handle.write(content)
    with open(base + "hourly.csv", "w", newline="", encoding="utf-8") as handle:
        writer = csv.writer(handle)
        writer.writerow(["time"] + [f"{name} {kind}" for name in groups for kind in ("api_gateway", "new_gateway", "conversion_pct")])
        for i, t in enumerate(hours):
            row = [datetime.fromtimestamp(t).astimezone().isoformat()]
            for g in groups.values():
                share = rate(g["old"][i], g["new"][i])
                row += [round(g["old"][i]), round(g["new"][i]), "" if share is None else f"{share:.1f}"]
            writer.writerow(row)
    png = render_png(base + "chart.svg", base + "chart.png", height)

    span = lambda series, frm, to: sum(series[t] for t in range(frm, to, HOUR))
    print(f"window: {clock(start)} to {clock(end)}, last hour {clock(hours[-1])}, overall {percent(rate(a, b))}")
    print("\ngroup | last hour api_gw | last hour new | conversion | basis | window total vs a week ago")
    for name, g in groups.items():
        value, caption, note = headline(g)
        now = sum(g["old"]) + sum(g["new"])
        change = f"{100 * (now / g['week'] - 1):+.1f}%" if g["week"] else "no data"
        print(f"{name} | {g['old'][-1]:,.0f} | {g['new'][-1]:,.0f} | {percent(value)} | {caption}, {note} | {change}")
    print("\napi | group | last hour api_gw | last hour new | conversion | window api_gw | window new")
    for name, group in config["groups"].items():
        for api in group["apis"]:
            x, y = old[api][hours[-1]], new_api[api][hours[-1]]
            print(f"{api} | {name} | {x:,.0f} | {y:,.0f} | {percent(rate(x, y))} | {span(old[api], start, end):,.0f} | {span(new_api[api], start, end):,.0f}")

    print("\nchecks")
    for name in groups:
        into = span(new[name], start - WEEK, end)
        gap = abs(into - forwarded[name]) / into if into >= SMALL else 0
        print(f"[{'x' if gap <= RECONCILE_LIMIT else '!'}] {name}: into the gateway {into:,.0f}, forwarded to backends {forwarded[name]:,.0f}")
    listed = {api for g in config["groups"].values() for api in g["apis"]}
    extra = {api: span(series, start, end) for api, series in old.items() if api not in listed and span(series, start, end)}
    print(f"[{'!' if extra else 'x'}] API Gateways with traffic outside the config: {', '.join(f'{k} {v:,.0f}' for k, v in extra.items()) or 'none'}")
    stray = {k: v for k, v in unmapped.items() if v >= 1}
    print(f"[{'!' if stray else 'x'}] backends behind the new gateway with no API: {', '.join(f'{k} {v:,.0f}' for k, v in stray.items()) or 'none'}")
    print(f"[{'x' if png else '-'}] chart.png" + ("" if png else ": not rendered, no Chrome found"))
    print(f"\nfiles: {base}")
    if args.open:
        subprocess.run(["open" if sys.platform == "darwin" else "xdg-open", base + "chart.html"], check=False)


if __name__ == "__main__":
    main()
