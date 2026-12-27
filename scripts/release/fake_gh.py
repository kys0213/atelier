#!/usr/bin/env python3
"""A gh for test_release.py. It reads and keeps its state in $FAKE_GH and makes tags in $FAKE_GH/origin.git."""
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

home = Path(os.environ["FAKE_GH"])
state = home / "releases.json"
releases = json.loads(state.read_text())
args = sys.argv[1:]


def value(flag):
    return args[args.index(flag) + 1]


def two_pages(items):
    print(json.dumps([items[:1], items[1:]]))


def closed_pulls(query):
    asked = {name: values[0] for name, values in parse_qs(query).items()}
    if asked["state"] != "closed":
        sys.exit("the tests only have closed pull requests")
    owner, branch = asked["head"].split(":", 1)
    return [
        pull for pull in json.loads((home / "pulls.json").read_text())
        if pull["base"]["ref"] == asked["base"] and pull["head"]["ref"] == branch and pull["head"]["user"]["login"] == owner
    ]


def draft_or_release(tag):
    found = [r for r in releases if r["tag_name"] == tag]
    if not found:
        sys.exit("release not found")
    return found[0]


with open(home / "calls.txt", "a") as calls:
    calls.write(" ".join(args) + "\n")

if args[:3] == ["api", "--paginate", "--slurp"]:
    url = urlsplit(args[3])
    if url.path.endswith("/pulls"):
        two_pages(closed_pulls(url.query))
    elif url.path.endswith("/releases"):
        two_pages(releases)
    else:
        sys.exit(f"fake gh does not know: {args}")
elif args[:3] == ["api", "--method", "POST"]:
    fields = dict(part.split("=", 1) for part in args if part.startswith(("ref=", "sha=")))
    done = subprocess.run(["git", "-C", home / "origin.git", "update-ref", fields["ref"], fields["sha"], ""])
    sys.exit(done.returncode)
elif args[:2] == ["release", "create"]:
    if "--verify-tag" not in args:
        sys.exit("without --verify-tag gh would make a missing tag")
    if "--notes-file" in args:
        shutil.copy(value("--notes-file"), home / "notes.md")
    releases.append({"tag_name": args[2], "draft": "--draft" in args, "prerelease": "--prerelease" in args})
elif args[:2] == ["release", "upload"]:
    draft_or_release(args[2])
    folder = home / "assets" / args[2]
    folder.mkdir(parents=True, exist_ok=True)
    for file in args[args.index("--clobber") + 1:]:
        shutil.copy(file, folder)
elif args[:2] == ["release", "download"]:
    draft_or_release(args[2])
    shutil.copytree(home / "assets" / args[2], value("--dir"), dirs_exist_ok=True)
elif args[:2] == ["release", "edit"]:
    release = draft_or_release(args[2])
    flags = dict(arg.removeprefix("--").split("=") for arg in args if "=" in arg)
    release.update({name: flags[name] == "true" for name in ("draft", "prerelease", "latest")})
elif args[:2] == ["attestation", "verify"]:
    if Path(args[2]).name == os.environ.get("FAKE_GH_UNATTESTED"):
        sys.exit("no attestation")
    needed = json.loads(os.environ["FAKE_GH_ATTESTATION"])
    if "--deny-self-hosted-runners" not in args or any(flag not in args or value(flag) != needed[flag] for flag in needed):
        sys.exit(f"the attestation is not checked against {needed}")
else:
    sys.exit(f"fake gh does not know: {args}")
state.write_text(json.dumps(releases))
