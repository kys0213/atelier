#!/usr/bin/env python3
"""Check a pull request that may change the version, and decide whether a commit on main releases one."""
import argparse
import os
import subprocess
import sys
import tomllib
from dataclasses import dataclass

from common import (
    Version, git, list_all, list_releases, plain, published, releases_of, run_script, say, version_of_tag, write_output,
)

VERSION_FILES = {"Cargo.toml", "Cargo.lock"}
TITLE = "chore(release):"
BRANCH = "release/"
USE_DISPATCH = "if it merged a release pull request, run the Release workflow on main with that version"


@dataclass(frozen=True)
class PullRequest:
    title: str
    branch: str
    source: str
    target: str
    repo: str

    @classmethod
    def from_environment(cls):
        names = ("TITLE", "HEAD_BRANCH", "HEAD_REPO", "BASE_BRANCH", "GITHUB_REPOSITORY")
        return cls(*(os.environ[name] for name in names))


def holds(*args):
    return subprocess.run(["git", *args], stderr=subprocess.DEVNULL).returncode == 0


def read_toml(commit, file):
    try:
        return tomllib.loads(git("show", f"{commit}:{file}"))
    except tomllib.TOMLDecodeError as error:
        sys.exit(f"cannot read {file} at {commit}: {error}")


def cargo_version(commit):
    return read_toml(commit, "Cargo.toml")["package"]["version"]


def raises_version(before, commit):
    old, new = cargo_version(before), cargo_version(commit)
    return old != new and Version.parse(new) > Version.parse(old)


def tagged_commit(version):
    ref = f"refs/tags/{version.tag}"
    return git("rev-parse", f"{ref}^{{commit}}").strip() if git("tag", "--list", version.tag) else None


def check_lock(commit, version):
    packages = read_toml(commit, "Cargo.lock")["package"]
    locked = [p["version"] for p in packages if p["name"] == "atelier" and "source" not in p]
    if locked != [version.text]:
        sys.exit(f"Cargo.lock has atelier {', '.join(locked) or 'nowhere'}, but Cargo.toml has {version.text}")


def check_new(commit, version):
    check_lock(commit, version)
    for tag in git("tag", "--list", "v*").split():
        if version <= version_of_tag(tag):
            sys.exit(f"{version.text} is not higher than the existing tag {tag}")


def check_files(base, head):
    others = set(git("diff", "--name-only", "--no-renames", base, head).splitlines()) - VERSION_FILES
    if others:
        sys.exit(f"a version pull request changes only Cargo.toml and Cargo.lock, not {', '.join(sorted(others))}")


def check_pull_request(base, head, pull_request):
    before, after = cargo_version(base), cargo_version(head)
    if before == after:
        if pull_request.branch.startswith(BRANCH):
            sys.exit(
                f"{BRANCH} branches are only for releases, but the version is still {after}: "
                f"raise the version or rename the branch {pull_request.branch!r}"
            )
        if pull_request.title.startswith(TITLE):
            sys.exit(f"the title starts with {TITLE!r}, but the version is still {after}")
        say(f"the version stays {after}")
        return
    version = Version.parse(after)
    if pull_request.source != pull_request.repo:
        source = repr(pull_request.source) if pull_request.source else "a deleted repository"
        sys.exit(f"only a branch of {pull_request.repo} may change the version, not a branch of {source}")
    if pull_request.target != "main":
        sys.exit(f"a version pull request goes to main, not to {pull_request.target!r}")
    changes = f"the version changes from {before} to {after}"
    if version < Version.parse(before):
        if pull_request.branch.startswith(BRANCH):
            sys.exit(f"{changes}, but {BRANCH} branches only raise the version: rename the branch {pull_request.branch!r}")
        if pull_request.title.startswith(TITLE):
            sys.exit(f"{changes}, so the title must not start with {TITLE!r}")
        check_files(base, head)
        check_lock(head, version)
        say(f"{changes}: merging this releases nothing")
        return
    if pull_request.branch != f"{BRANCH}{after}":
        sys.exit(f"{changes}, so the branch must be '{BRANCH}{after}', not {pull_request.branch!r}")
    if pull_request.title != f"{TITLE} {after}":
        sys.exit(f"{changes}, so the title must be '{TITLE} {after}', not {pull_request.title!r}")
    check_files(base, head)
    check_new(head, version)
    say(f"merging this releases {after}")


def check_tag(version, commit):
    tagged = tagged_commit(version)
    if tagged not in (None, commit):
        sys.exit(f"{version.tag} already exists at {tagged}, not at {commit}")


def plan(version, commit, repo):
    if cargo_version(commit) != version.text:
        sys.exit(f"Cargo.toml at {commit} has {cargo_version(commit)}, not {version.text}")
    if tagged_commit(version) is None:
        check_new(commit, version)
    else:
        check_lock(commit, version)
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
    print(f"::{level}::no release: {plain(reason)}")
    write_output("release", "false")


def plan_push(before, commit, repo):
    if not before.strip("0") or not holds("cat-file", "-e", f"{before}^{{commit}}"):
        no_release(f"the commit before this push is unknown; {USE_DISPATCH}", "warning")
        return
    if not raises_version(before, commit):
        old, new = cargo_version(before), cargo_version(commit)
        no_release(f"the version stays {new}" if old == new else f"{new} is not higher than {old}, the version before this push")
        return
    version = Version.parse(cargo_version(commit))
    check_tag(version, commit)
    plan(version, commit, repo)


def merged_release(version, repo):
    """Find the commit that the last merged pull request from the release branch of this repository made on main."""
    branch = f"{BRANCH}{version.text}"
    head = f"{repo.split('/')[0]}:{branch}"
    pulls = list_all(f"repos/{repo}/pulls?state=closed&base=main&head={head}&per_page=100")
    merged = [pull for pull in pulls if pull["merged_at"] and (pull["head"]["repo"] or {}).get("full_name") == repo]
    if not merged:
        sys.exit(f"no merged pull request from {branch} to main, so {version.text} is not released")
    return max(merged, key=lambda pull: pull["merged_at"])["merge_commit_sha"]


def plan_dispatch(text, ref, main, repo):
    if ref != "refs/heads/main":
        sys.exit(f"run this workflow on main, not on {ref}")
    version = Version.parse(text)
    commit = merged_release(version, repo)
    check_tag(version, commit)
    if tagged_commit(version) is None and cargo_version(main) != version.text:
        sys.exit(f"main has {cargo_version(main)}, not {version.text}, and there is no tag to continue from")
    if not holds("merge-base", "--is-ancestor", commit, main):
        sys.exit(f"{commit} is not on main")
    if not raises_version(f"{commit}^1", commit):
        sys.exit(f"{commit} did not raise the version, so {version.text} is not released")
    plan(version, commit, repo)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    pull_request = commands.add_parser("pull-request")
    pull_request.add_argument("--base", required=True)
    pull_request.add_argument("--head", required=True)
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
        check_pull_request(args.base, args.head, PullRequest.from_environment())
    elif args.command == "push":
        plan_push(args.before, args.sha, args.repo)
    else:
        plan_dispatch(args.version, args.ref, args.sha, args.repo)


if __name__ == "__main__":
    run_script(main)
