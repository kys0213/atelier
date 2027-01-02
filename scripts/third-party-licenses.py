#!/usr/bin/env python3
"""Generate THIRD-PARTY-LICENSES.md from Cargo.lock, the pinned toolchain and NOTICE.md, or verify it with --check."""
import hashlib
import html
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "THIRD-PARTY-LICENSES.md"
PLATFORMS = ("aarch64-apple-darwin", "x86_64-unknown-linux-musl")
OTHER_PLATFORM_CRATES = ("fortanix-sgx-abi", "r-efi", "r-efi-alloc", "vex-sdk")
LICENSE_FILE = re.compile(r"(licen[sc]e|copying|copyright|notice|unlicense)", re.I)
LICENSE_FOLDER = re.compile(r"licen[sc]es?", re.I)
NOT_A_NOTICE = {".c", ".cc", ".cpp", ".h", ".js", ".json", ".py", ".rs", ".s", ".sh", ".toml", ".ts", ".yaml", ".yml"}
NOT_IN_BINARY = {"bench", "benches", "example", "examples", "fixtures", "fuzz", "test", "testdata", "tests"}


def dependencies(platform):
    metadata = json.loads(
        subprocess.run(
            ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", platform],
            cwd=ROOT, check=True, stdout=subprocess.PIPE,
        ).stdout
    )
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    reached, queue = set(), [metadata["resolve"]["root"]]
    while queue:
        for dep in nodes[queue.pop()]["deps"]:
            shipped = any(kind["kind"] != "dev" for kind in dep["dep_kinds"])
            if shipped and dep["pkg"] not in reached:
                reached.add(dep["pkg"])
                queue.append(dep["pkg"])
    return [packages[i] for i in reached]


def is_license_file(path):
    *folders, name = path.parts
    if path.suffix.lower() in NOT_A_NOTICE or NOT_IN_BINARY.intersection(f.lower() for f in folders):
        return False
    return bool(LICENSE_FILE.match(name)) or any(LICENSE_FOLDER.fullmatch(f) for f in folders)


def license_files(folder):
    paths = (f.relative_to(folder) for f in folder.rglob("*") if f.is_file())
    return sorted(path for path in paths if is_license_file(path))


def normalized(text):
    return "\n".join(line.rstrip() for line in text.replace("\r\n", "\n").split("\n")).strip("\n")


def license_texts(package):
    folder = Path(package["manifest_path"]).parent
    files = license_files(folder)
    if not files:
        sys.exit(f"{package['name']} {package['version']} ships no license file")
    for file in files:
        yield file.as_posix(), normalized((folder / file).read_text(encoding="utf-8"))


def pinned_toolchain():
    return re.search(r'^channel = "(.+)"$', (ROOT / "rust-toolchain.toml").read_text(encoding="utf-8"), re.M)[1]


def rustc(*args):
    return subprocess.run(["rustc", *args], cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout.strip()


def toolchain_notices(version):
    active = rustc("--version").split()[1]
    if active != version:
        sys.exit(f"rustc is {active}, but rust-toolchain.toml pins {version}")
    return Path(rustc("--print", "sysroot")) / "share/doc/rust"


def plain_text(markup):
    lines = (line.strip() for line in html.unescape(re.sub(r"<[^>]+>", "", markup)).split("\n"))
    return re.sub(r"\n{2,}", "\n\n", "\n".join(lines)).strip("\n")


def split_library_notices(page):
    """Split COPYRIGHT-library.html into the text on the library itself and its dependencies."""
    own, _, dependencies = page[page.index('<h2 id="short-version">'):].partition('<h2 id="out-of-tree-dependencies">')
    crates = []
    for block in dependencies.split("<h3>")[1:]:
        name, version = re.match(r"\W*(\S+?)-(\d\S*)</h3>", block).groups()
        files = re.findall(r"<summary><code>(.+?)</code></summary>\s*<pre>(.*?)</pre>", block, re.S)
        if len(files) != block.count("<pre"):
            sys.exit(f"cannot read the notices of {name} {version} in COPYRIGHT-library.html")
        crates.append({
            "name": name,
            "version": version,
            "license": html.unescape(re.search(r"<b>License:</b> (.+?)</p>", block)[1]),
            "source": html.unescape(re.search(r'<b>URL:</b> <a href="(.+?)"', block)[1]),
            "texts": [(html.unescape(file), normalized(html.unescape(text))) for file, text in files],
        })
    if not crates:
        sys.exit("COPYRIGHT-library.html lists no dependencies")
    return plain_text(own), crates


def for_our_platforms(crates):
    stale = set(OTHER_PLATFORM_CRATES) - {crate["name"] for crate in crates}
    if stale:
        sys.exit(f"COPYRIGHT-library.html no longer lists {', '.join(sorted(stale))}; update OTHER_PLATFORM_CRATES")
    kept = [crate for crate in crates if crate["name"] not in OTHER_PLATFORM_CRATES]
    for crate in kept:
        if not crate["texts"]:
            sys.exit(f"COPYRIGHT-library.html has no license text for {crate['name']} {crate['version']}")
    return kept


def license_ids(text):
    expressions = re.findall(r"^License: (.+)$", text, re.M)
    return sorted({name for e in expressions for name in re.split(r"[()\s]+|\b(?:AND|OR|WITH)\b", e) if name})


def recorded_text(path, source, sha256):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != sha256:
        sys.exit(f"{path} is not the text recorded from {source}")
    return normalized(data.decode("utf-8"))


def require(record, keys, owner):
    for key in keys:
        if not record.get(key):
            sys.exit(f"components.json has no {key} for {owner}")


def toolchain_components(version, licenses=ROOT / "LICENSES"):
    """Read the parts of the toolchain that COPYRIGHT-library.html leaves out."""
    folder = licenses / f"rust-{version}"
    if not folder.is_dir():
        sys.exit(
            f"{folder} is missing: collect the notices of the parts that Rust {version} links into the binary "
            "but leaves out of COPYRIGHT-library.html (musl, LLVM runtimes, crates in library/Cargo.lock)"
        )
    components = json.loads((folder / "components.json").read_text(encoding="utf-8"))
    listed = {f"{c['name']}-{c['version']}" for c in components}
    present = {f.name for f in folder.iterdir()} - {"components.json", ".DS_Store"}
    if listed != present:
        sys.exit(f"components.json and the notices in {folder} differ: {', '.join(sorted(listed ^ present))}")
    for component in components:
        owner = f"{component['name']} {component['version']}"
        require(component, ("source", "files"), owner)
        home = folder / f"{component['name']}-{component['version']}"
        recorded = component["files"]
        for file, record in recorded.items():
            require(record, ("source", "sha256"), f"{owner} {file}")
        present = {f.relative_to(home).as_posix() for f in home.rglob("*") if f.is_file() and f.name != ".DS_Store"}
        if present - recorded.keys():
            sys.exit(f"{home} has files that are not in components.json: {', '.join(sorted(present - recorded.keys()))}")
        if recorded.keys() - present:
            sys.exit(f"{home} has files missing: {', '.join(sorted(recorded.keys() - present))}")
        yield component, [(file, recorded_text(home / file, **recorded[file])) for file in sorted(recorded)]


def built_in_works(root=ROOT):
    """Read the works that the rules and skills in the binary come from."""
    works = (root / "NOTICE.md").read_text(encoding="utf-8").split("\n## ")[1:]
    for work in works:
        title, _, body = work.partition("\n")
        files = re.findall(r"`([^`]*(?:LICENSE-|LICENSES/)[^`]*\.txt)`", body)
        if files:
            yield title, body.strip("\n"), [(f, normalized((root / f).read_text(encoding="utf-8"))) for f in files]
        elif "`THIRD-PARTY-LICENSES.md`" not in body:
            sys.exit(f"NOTICE.md names no license file for {title}")


def render():
    toolchain = pinned_toolchain()
    notices = toolchain_notices(toolchain)
    library, library_crates = split_library_notices((notices / "COPYRIGHT-library.html").read_text(encoding="utf-8"))
    packages = {(p["name"], p["version"]): p for platform in PLATFORMS for p in dependencies(platform)}
    lines = [
        "# Third-party licenses",
        "",
        "Notices for what goes into the `atelier` binary for " + " and ".join(f"`{p}`" for p in PLATFORMS) + ".",
        "The license texts follow the tables.",
        "",
        "Generated by `python3 scripts/third-party-licenses.py`. Do not edit by hand.",
        "",
        "## Rust crates",
        "",
        "Includes build scripts and procedural macros. Test-only crates are left out.",
        "",
        "| Crate | Version | License | Source |",
        "|---|---|---|---|",
    ]
    users = {}

    def add(label, text):
        labels = users.setdefault(text, [])
        if label not in labels:
            labels.append(label)

    for (name, version), package in sorted(packages.items()):
        source = package["repository"] or f"https://crates.io/crates/{name}"
        lines.append(f"| {name} | {version} | {package['license']} | {source} |")
        for file, text in license_texts(package):
            add(f"{name} {version} (`{file}`)", text)
    lines += [
        "",
        "## Rust standard library",
        "",
        f"Version {toolchain}, from the `COPYRIGHT-library.html` of the toolchain. Left out, because they are only for",
        "platforms without an `atelier` binary: " + ", ".join(f"`{name}`" for name in OTHER_PLATFORM_CRATES) + ".",
        "Some of the crates below are not in the binary either.",
        "",
        "| Crate | Version | License | Source |",
        "|---|---|---|---|",
    ]
    add(f"Rust standard library {toolchain} (`COPYRIGHT-library.html`)", library)
    for name in license_ids(library):
        text = normalized((notices / "licenses" / f"{name}.txt").read_text(encoding="utf-8"))
        add(f"Rust standard library {toolchain} (`{name}.txt`)", text)
    for crate in for_our_platforms(library_crates):
        lines.append(f"| {crate['name']} | {crate['version']} | {crate['license']} | {crate['source']} |")
        for file, text in crate["texts"]:
            add(f"{crate['name']} {crate['version']} (`{file}`)", text)
    lines += [
        "",
        "## Other parts of the Rust toolchain",
        "",
        "Linked into the binary, but not listed in `COPYRIGHT-library.html`.",
        "",
        "| Component | Version | License | Source | Binaries |",
        "|---|---|---|---|---|",
    ]
    for component, texts in toolchain_components(toolchain):
        lines.append("| " + " | ".join(component[k] for k in ("name", "version", "license", "source", "binaries")) + " |")
        for file, text in texts:
            add(f"{component['name']} {component['version']} (`{file}`)", text)
    lines += ["", "## Works in the rules and skills", "", "The binary holds the files under `assets/`."]
    for title, body, texts in built_in_works():
        lines += ["", f"### {title}", "", body]
        for file, text in texts:
            add(f"{title} (`{file}`)", text)
    for text, names in sorted(users.items(), key=lambda item: item[1]):
        lines += ["", "## " + ", ".join(names), "", "````text", text, "````"]
    return "\n".join(lines) + "\n"


def main():
    expected = render()
    if sys.argv[1:] == ["--check"]:
        if not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != expected:
            sys.exit("THIRD-PARTY-LICENSES.md does not match Cargo.lock, the toolchain and NOTICE.md; run scripts/third-party-licenses.py")
        print("third-party licenses: ok")
    elif sys.argv[1:]:
        sys.exit("usage: third-party-licenses.py [--check]")
    else:
        OUTPUT.write_text(expected, encoding="utf-8")


if __name__ == "__main__":
    main()
