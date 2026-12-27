#!/usr/bin/env python3
"""Make the tag, fill the draft release, and publish it once every asset is verified."""
import argparse
import sys
import tempfile
from pathlib import Path

from common import (
    SUMS, Version, assets, check_not_reverted, gh, git, is_version_tag, list_releases, published, release_notes,
    releases_of, remote_main, run_script, say, version_of_tag,
)
from package import checksums

WORKFLOW = ".github/workflows/release.yml"


def tagged_commit(version):
    """Read the tag from the remote. An annotated tag also has a ^{} line with its commit."""
    ref = f"refs/tags/{version.tag}"
    lines = git("ls-remote", "origin", ref, f"{ref}^{{}}").splitlines()
    found = {name: commit for commit, name in (line.split("\t") for line in lines)}
    return found.get(f"{ref}^{{}}", found.get(ref))


def check_tag(version, sha):
    tagged = tagged_commit(version)
    if tagged != sha:
        sys.exit(f"{version.tag} is at {tagged}, not at {sha}")


def make_tag(version, sha, repo):
    if tagged_commit(version) is None:
        check_not_reverted(version, sha, remote_main())
        gh("api", "--method", "POST", f"repos/{repo}/git/refs", "-f", f"ref=refs/tags/{version.tag}", "-f", f"sha={sha}")
    check_tag(version, sha)


def is_published(version, releases):
    if releases_of(published(releases), version):
        say(f"{version.tag} is already published; nothing changes")
        return True
    return False


def make_draft(version, repo, notes):
    kind = ["--prerelease"] if version.prerelease else []
    with tempfile.TemporaryDirectory() as temporary:
        file = Path(temporary) / "notes.md"
        file.write_text(notes, encoding="utf-8")
        # gh puts the notes from the file before the generated ones.
        gh("release", "create", version.tag, "--repo", repo, "--draft", "--verify-tag",
           "--title", version.tag, "--notes-file", file, "--generate-notes", *kind)


def fill_draft(version, sha, repo, folder):
    check_tag(version, sha)
    releases = list_releases(repo)
    if is_published(version, releases):
        return
    drafts = releases_of(releases, version)
    if len(drafts) > 1:
        sys.exit(f"{version.tag} has {len(drafts)} drafts; delete all but one")
    if not drafts:
        make_draft(version, repo, release_notes(version, sha))
    gh("release", "upload", version.tag, "--repo", repo, "--clobber", *(folder / asset.name for asset in assets()))


def check_files(folder):
    expected, actual = {asset.name for asset in assets()}, {file.name for file in folder.iterdir()}
    if expected != actual:
        missing, extra = sorted(expected - actual), sorted(actual - expected)
        sys.exit(f"the draft does not match assets.txt: missing {missing}, unexpected {extra}")
    if (folder / SUMS).read_text(encoding="utf-8") != checksums(folder):
        sys.exit(f"{SUMS} does not match the files of the draft")


def check_attestations(folder, repo, run_sha):
    for asset in assets():
        if asset.attest:
            gh("attestation", "verify", folder / asset.name, "--repo", repo, "--signer-workflow", f"{repo}/{WORKFLOW}",
               "--source-ref", "refs/heads/main", "--source-digest", run_sha, "--deny-self-hosted-runners")


def is_latest(version, releases):
    tags = [release["tag_name"] for release in published(releases) if not release["prerelease"]]
    stable = [version_of_tag(tag) for tag in tags if is_version_tag(tag)]
    return not version.prerelease and all(version > other for other in stable)


def publish(version, sha, repo, run_sha):
    check_tag(version, sha)
    releases = list_releases(repo)
    if is_published(version, releases):
        return
    with tempfile.TemporaryDirectory() as temporary:
        folder = Path(temporary)
        gh("release", "download", version.tag, "--repo", repo, "--dir", folder)
        check_files(folder)
        check_attestations(folder, repo, run_sha)
    check_not_reverted(version, sha, remote_main())
    gh("release", "edit", version.tag, "--repo", repo, "--draft=false",
       f"--prerelease={str(version.prerelease).lower()}", f"--latest={str(is_latest(version, releases)).lower()}")
    say(f"published {version.tag}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("tag", "draft", "publish"):
        command = commands.add_parser(name)
        command.add_argument("--version", type=Version.parse, required=True)
        command.add_argument("--sha", required=True)
        command.add_argument("--repo", required=True)
        if name == "draft":
            command.add_argument("--dir", type=Path, required=True)
        if name == "publish":
            command.add_argument("--run-sha", required=True, help="the commit that the workflow itself runs from")
    args = parser.parse_args()
    if args.command == "tag":
        make_tag(args.version, args.sha, args.repo)
    elif args.command == "draft":
        fill_draft(args.version, args.sha, args.repo, args.dir)
    else:
        publish(args.version, args.sha, args.repo, args.run_sha)


if __name__ == "__main__":
    run_script(main)
