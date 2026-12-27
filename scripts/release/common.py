"""What the release scripts share: commands, versions, tags, notes, main, releases and the asset list."""
import json
import os
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

SUMS = "SHA256SUMS"
VERSION = re.compile(r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-rc\.(0|[1-9][0-9]*))?")
# GitHub refuses a release body of more than 125,000 characters without telling how it counts them, and it adds the
# list of pull requests to the notes. This is in bytes of UTF-8, which are never fewer than the characters.
MAX_NOTES = 50_000


def plain(text):
    """GitHub Actions runs '::name::' at the start of an output line and '##[name]' anywhere in it as a command."""
    line = "".join(char if char.isprintable() else repr(char)[1:-1] for char in text)
    return line.replace("::", ": :").replace("##[", "## [")


def say(text):
    print(plain(text))


def run_script(main):
    try:
        main()
    except SystemExit as stop:
        if isinstance(stop.code, str):
            sys.exit(plain(stop.code))
        raise


def run(*command):
    done = subprocess.run([str(part) for part in command], stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8")
    if done.returncode:
        sys.exit(f"{' '.join(str(part) for part in command)} failed ({done.returncode}): {done.stderr.strip()}")
    return done.stdout


def git(*args):
    return run("git", *args)


def gh(*args):
    return run("gh", *args)


@dataclass(frozen=True, order=True)
class Version:
    order: tuple
    text: str = field(compare=False)

    @classmethod
    def parse(cls, text):
        found = VERSION.fullmatch(text)
        if not found:
            sys.exit(f"{text!r} is not a version: use X.Y.Z or X.Y.Z-rc.N")
        *numbers, rc = found.groups()
        return cls((*map(int, numbers), rc is None, int(rc or 0)), text)

    @property
    def tag(self):
        return f"v{self.text}"

    @property
    def prerelease(self):
        return not self.order[3]


def version_of_tag(tag):
    return Version.parse(tag.removeprefix("v"))


def is_version_tag(tag):
    return tag.startswith("v") and VERSION.fullmatch(tag.removeprefix("v")) is not None


def read_toml(commit, file):
    try:
        return tomllib.loads(git("show", f"{commit}:{file}"))
    except tomllib.TOMLDecodeError as error:
        sys.exit(f"cannot read {file} at {commit}: {error}")


def cargo_version(commit):
    return read_toml(commit, "Cargo.toml")["package"]["version"]


def release_notes(version, commit):
    file = f"release-notes/{version.text}.md"
    mode = git("ls-tree", commit, "--", file).partition(" ")[0]
    if mode not in ("", "100644", "100755"):
        sys.exit(f"{file} is not a regular file at {commit}: replace it on main first, before the version pull request")
    try:
        notes = git("cat-file", "blob", f"{commit}:{file}") if mode else ""
    except UnicodeDecodeError:
        sys.exit(f"{file} is not UTF-8 at {commit}: save it as UTF-8 on main first, before the version pull request")
    if not notes.strip():
        sys.exit(f"{file} is missing or empty at {commit}: merge it into main first, before the version pull request")
    size = len(notes.encode())
    if size > MAX_NOTES:
        sys.exit(
            f"{file} has {size} bytes at {commit}, more than {MAX_NOTES}: "
            "shorten it on main first, before the version pull request"
        )
    return notes


def remote_main():
    """Fetch main as it is now. In a rerun actions/checkout sets origin/main to the commit of the first run."""
    git("fetch", "--quiet", "--no-tags", "origin", "refs/heads/main")
    return git("rev-parse", "FETCH_HEAD").strip()


def check_not_reverted(version, commit, main):
    """Stop if the version became lower on main after the commit, even if it is higher again now."""
    history = git("rev-list", "--first-parent", main).split()
    if commit not in history:
        sys.exit(f"{commit} is not on main")
    for later in reversed(history[:history.index(commit)]):
        if Version.parse(cargo_version(later)) < version:
            sys.exit(f"{version.text} was reverted: main has {cargo_version(later)} at {later}, so it is not released")


def published(releases):
    return [release for release in releases if not release["draft"]]


def list_all(path):
    return [item for page in json.loads(gh("api", "--paginate", "--slurp", path)) for item in page]


def list_releases(repo):
    return list_all(f"repos/{repo}/releases?per_page=100")


def releases_of(releases, version):
    return [release for release in releases if release["tag_name"] == version.tag]


@dataclass(frozen=True)
class Asset:
    name: str
    checksum: bool
    attest: bool


def assets():
    found = []
    for line in Path(__file__).with_name("assets.txt").read_text(encoding="utf-8").splitlines():
        if line and not line.startswith("#"):
            name, *roles = line.split()
            unknown = set(roles) - {"checksum", "attest"}
            if unknown:
                sys.exit(f"assets.txt: unknown word for {name}: {', '.join(sorted(unknown))}")
            found.append(Asset(name, "checksum" in roles, "attest" in roles))
    return found


def write_output(name, value):
    say(f"{name}={value}")
    if "GITHUB_OUTPUT" in os.environ:
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            output.write(f"{name}<<END_OF_VALUE\n{value}\nEND_OF_VALUE\n")
