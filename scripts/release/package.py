#!/usr/bin/env python3
"""Pack a built binary, check the archive, and assemble the files of a release. Run from the repository root."""
import argparse
import hashlib
import shutil
import sys
import tarfile
import tempfile
import tomllib
from pathlib import Path

from common import SUMS, assets, run, run_script, say, write_output

DOCUMENTS = ("LICENSE", "THIRD-PARTY-LICENSES.md")


def archive_name(target):
    return f"atelier-{target}.tar.gz"


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def checksums(folder):
    return "".join(f"{sha256(folder / asset.name)}  {asset.name}\n" for asset in assets() if asset.checksum)


def pack(target, out):
    def plain(member):
        member.uid = member.gid = 0
        member.uname = member.gname = ""
        member.mode = 0o755 if member.name == "atelier" else 0o644
        return member

    out.mkdir(parents=True, exist_ok=True)
    with tarfile.open(out / archive_name(target), "w:gz") as archive:
        archive.add(Path("target", target, "release", "atelier"), "atelier", filter=plain)
        for name in DOCUMENTS:
            archive.add(name, name, filter=plain)


def check_static(binary):
    if "INTERP" in run("readelf", "-lW", binary) or "NEEDED" in run("readelf", "-dW", binary):
        sys.exit("the Linux binary is not statically linked")


def check(target, folder, images):
    expected = f"atelier {tomllib.loads(Path('Cargo.toml').read_text(encoding='utf-8'))['package']['version']}\n"

    def check_version(where, *command):
        shown = run(*command, "--version")
        if shown != expected:
            sys.exit(f"--version {where} prints {shown!r}, not {expected!r}")

    with tempfile.TemporaryDirectory() as temporary, tarfile.open(folder / archive_name(target)) as archive:
        members = archive.getmembers()
        if sorted(m.name for m in members) != sorted(("atelier", *DOCUMENTS)) or not all(m.isreg() for m in members):
            sys.exit(f"{archive_name(target)} holds {', '.join(m.name for m in members)}")
        archive.extractall(temporary, filter="data")
        binary = Path(temporary, "atelier")
        if target.endswith("-linux-musl"):
            check_static(binary)
        check_version("on this machine", binary)
        for image in images:
            mount = ("--platform", "linux/amd64", "--volume", f"{temporary}:/release:ro")
            check_version(f"in {image}", "docker", "run", "--rm", "--network", "none", *mount, image, "/release/atelier")
    say(f"{archive_name(target)}: ok")


def assemble(archives, out):
    out.mkdir(parents=True, exist_ok=True)
    listed = assets()
    for asset in listed:
        if asset.name != SUMS:
            source = (archives if asset.name.endswith(".tar.gz") else Path()) / asset.name
            if not source.is_file():
                sys.exit(f"{asset.name} is missing, so the release cannot be assembled")
            shutil.copyfile(source, out / asset.name)
    (out / SUMS).write_text(checksums(out), encoding="utf-8")
    write_output("attest", "\n".join(str(out / asset.name) for asset in listed if asset.attest))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("pack", "check"):
        command = commands.add_parser(name)
        command.add_argument("--target", required=True)
        command.add_argument("--dir", type=Path, required=True)
    command.add_argument("--image", action="append", default=[], help="also run the binary in this container image")
    command = commands.add_parser("assemble")
    command.add_argument("--archives", type=Path, required=True)
    command.add_argument("--dir", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "pack":
        pack(args.target, args.dir)
    elif args.command == "check":
        check(args.target, args.dir, args.image)
    else:
        assemble(args.archives, args.dir)


if __name__ == "__main__":
    run_script(main)
