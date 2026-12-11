#!/usr/bin/env python3
"""Build site/versions.json out of the repository's releases.

Run by CI after a tag is published, and safe to run by hand:

    GH_TOKEN=... python3 scripts/gen_versions.py

The file is what the site reads to draw the download buttons and what the program
reads to answer "is there a newer version?". Keeping it generated means the site
never drifts from the releases.
"""

import json
import os
import re
import sys
import urllib.request
from datetime import date

REPO = os.environ.get("GITHUB_REPOSITORY", "StudioLexair/rustcopy")
TOKEN = os.environ.get("GH_TOKEN") or os.environ.get("GITHUB_TOKEN") or ""
OUT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "site", "versions.json")

# name fragment -> (os, arch, kind)
RULES = [
    ("rustcopy-linux", "linux", "x64", "cli"),
    ("rustcopy-cli", "windows", "x64", "cli"),
    ("RustCopy-Setup", "windows", "x64", "setup"),
    ("rustcopy-arm", "windows", "arm64", "gui"),
    ("rustcopy", "windows", "x64", "cli"),
    ("RustCopy", "windows", "x64", "gui"),
]


def api(path):
    req = urllib.request.Request(
        f"https://api.github.com{path}",
        headers={
            "Accept": "application/vnd.github+json",
            "User-Agent": "rustcopy-versions",
            **({"Authorization": f"Bearer {TOKEN}"} if TOKEN else {}),
        },
    )
    with urllib.request.urlopen(req, timeout=30) as r:
        return json.load(r)


def classify(name):
    for needle, os_name, arch, kind in RULES:
        if needle in name:
            return os_name, arch, kind
    return "other", "any", "cli"


def clean_notes(body):
    if not body:
        return "", ""
    # The release notes carry the Spanish half after a line with only "---" when the
    # maintainer writes both; otherwise the whole text is the English one.
    parts = re.split(r"\n-{3,}\n", body, maxsplit=1)
    if len(parts) == 2:
        return parts[1].strip(), parts[0].strip()
    return "", body.strip()


def main():
    releases = api(f"/repos/{REPO}/releases?per_page=20")
    out = {"generated": date.today().isoformat(), "latest": None, "site": "https://rustcopy.pages.dev/", "all": []}

    for rel in releases:
        if rel.get("draft"):
            continue
        notes_es, notes_en = clean_notes(rel.get("body"))
        assets = []
        for a in rel.get("assets", []):
            name = a["name"]
            if name.endswith(".json") or name in ("RELEASES", "RELEASES-osx"):
                continue
            os_name, arch, kind = classify(name)
            digest = (a.get("digest") or "").replace("sha256:", "")
            assets.append(
                {
                    "name": name,
                    "os": os_name,
                    "arch": arch,
                    "kind": kind,
                    "size": a.get("size", 0),
                    "url": a.get("browser_download_url", ""),
                    **({"sha256": digest} if digest else {}),
                }
            )
        if not assets:
            continue
        entry = {
            "tag": rel["tag_name"],
            "date": (rel.get("published_at") or "")[:10],
            "notes_es": notes_es,
            "notes_en": notes_en,
            "prerelease": bool(rel.get("prerelease")),
            "assets": sorted(assets, key=lambda a: (a["os"] != "windows", a["kind"] != "gui", a["name"])),
        }
        out["all"].append(entry)

    out["all"].sort(key=lambda e: e["tag"], reverse=True)
    stable = [e for e in out["all"] if not e["prerelease"]]
    out["latest"] = (stable or out["all"])[0]["tag"] if out["all"] else None

    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    with open(OUT, "w", encoding="utf-8") as f:
        json.dump(out, f, indent=2, ensure_ascii=False)
        f.write("\n")
    print(f"{OUT}: {len(out['all'])} versions, latest {out['latest']}")


if __name__ == "__main__":
    try:
        main()
    except Exception as e:  # noqa: BLE001 - CI must not fail a release over the site manifest
        print(f"gen_versions: {e}", file=sys.stderr)
        sys.exit(1)
