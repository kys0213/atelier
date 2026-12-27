#!/usr/bin/env python3
"""Check a pull request that may change the version, and decide whether a commit on main releases one."""
import argparse
import subprocess
import sys
import tomllib

from common import Version, git, list_releases, published, releases_of, version_of_tag, write_output

VERSION_FILES = {"Cargo.toml", "Cargo.lock"}
TITLE = "chore(release):"
USE_DISPATCH = "to release this version, run the Release workflow on main with its number"


def holds(*args):
    return subprocess.run(["git", *args], stderr=subprocess.DEVNULL).returncode == 0


def cargo_version(commit):
    return tomllib.loads(git("show", f"{commit}:Cargo.toml"))["package"]["version"]


def tagged_commit(version):
    ref = f"refs/tags/{version.tag}"
    return git("rev-parse", f"{ref}^{{commit}}").strip() if git("tag", "--list", version.tag) else None


def check_lock(commit, version):
    packages = tomllib.loads(git("show", f"{commit}:Cargo.lock"))["package"]
    locked = [p["version"] for p in packages if p["name"] == "atelier" and "source" not in p]
    if locked != [version.text]:
        sys.exit(f"Cargo.lock has atelier {', '.join(locked) or 'nowhere'}, but Cargo.toml has {version.text}")


def check_new(commit, version):
    check_lock(commit, version)
    for tag in git("tag", "--list", "v*").split():
        if version <= version_of_tag(tag):
            sys.exit(f"{version.text} is not higher than the existing tag {tag}")


def check_pull_request(base, head, base_branch, title):
    before, after = cargo_version(base), cargo_version(head)
    if before == after:
        if title.startswith(TITLE):
            sys.exit(f"the title starts with {TITLE!r}, but the version is still {after}")
        print(f"the version stays {after}")
        return
    version = Version.parse(after)
    if base_branch != "main":
        sys.exit(f"a version pull request goes to main, not to {base_branch}")
    if title != f"{TITLE} {after}":
        sys.exit(f"the version changes from {before} to {after}, so the title must be '{TITLE} {after}'")
    others = set(git("diff", "--name-only", "--no-renames", base, head).splitlines()) - VERSION_FILES
    if others:
        sys.exit(f"a version pull request changes only Cargo.toml and Cargo.lock, not {', '.join(sorted(others))}")
    check_new(head, version)
    print(f"merging this releases {after}")


def plan(version, commit, main, repo):
    if cargo_version(commit) != version.text:
        sys.exit(f"Cargo.toml at {commit} has {cargo_version(commit)}, not {version.text}")
    if tagged_commit(version) is None:
        check_new(commit, version)
    else:
        check_lock(commit, version)
        if not holds("merge-base", "--is-ancestor", commit, main):
            sys.exit(f"{version.tag} is at {commit}, which is not on main")
    if releases_of(published(list_releases(repo)), version):
        no_release(f"{version.tag} is already published")
        return
    if not holds("cat-file", "-e", f"{commit}:install.sh"):
        sys.exit(f"install.sh is not in {commit}: a release needs it, so no tag was made")
    write_output("release", "true")
    write_output("version", version.text)
    write_output("tag", version.tag)
    write_output("sha", commit)


def no_release(reason, level="notice"):
    print(f"::{level}::no release: {reason}")
    write_output("release", "false")


def plan_push(before, commit, repo):
    if not before.strip("0") or not holds("cat-file", "-e", f"{before}^{{commit}}"):
        no_release(f"the commit before this push is unknown; {USE_DISPATCH}", "warning")
        return
    old, new = cargo_version(before), cargo_version(commit)
    if old == new:
        no_release(f"the version stays {new}")
        return
    version = Version.parse(new)
    tagged = tagged_commit(version)
    if tagged not in (None, commit):
        sys.exit(f"{version.tag} already exists at {tagged}, not at {commit}")
    plan(version, commit, commit, repo)


def plan_dispatch(text, ref, main, repo):
    if ref != "refs/heads/main":
        sys.exit(f"run this workflow on main, not on {ref}")
    version = Version.parse(text)
    plan(version, tagged_commit(version) or main, main, repo)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    pull_request = commands.add_parser("pull-request")
    pull_request.add_argument("--base", required=True)
    pull_request.add_argument("--head", required=True)
    pull_request.add_argument("--base-branch", required=True)
    pull_request.add_argument("--title", required=True)
    push = commands.add_parser("push")
    push.add_argument("--before", required=True)
    dispatch = commands.add_parser("dispatch")
    dispatch.add_argument("--version", required=True)
    dispatch.add_argument("--ref", required=True)
    for command in (push, dispatch):
        command.add_argument("--sha", required=True)
        command.add_argument("--repo", required=True)
    args = parser.parse_args()
    if args.command == "pull-request":
        check_pull_request(args.base, args.head, args.base_branch, args.title)
    elif args.command == "push":
        plan_push(args.before, args.sha, args.repo)
    else:
        plan_dispatch(args.version, args.ref, args.sha, args.repo)


if __name__ == "__main__":
    main()
