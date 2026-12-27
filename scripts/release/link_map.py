#!/usr/bin/env python3
"""Refuse a Linux binary with code whose license is not confirmed, by the GNU ld map of the build that made it."""
import argparse
import re
import sys
from dataclasses import dataclass
from pathlib import Path

from common import run_script, say

DIVISION = {"__udivti3", "__umodti3", "__divti3", "__modti3"}
CRATE = "compiler_builtins"
NEEDED = {"main": "atelier-", "__libc_start_main": "libc.a("}
MEMORY_MAP = "\nLinker script and memory map\n"
TEXT = re.compile(r"^\.text +0x[0-9a-f]+ +0x([0-9a-f]+)\n((?: .*\n|\n)*)", re.M)
OUTPUT = re.compile(r"^OUTPUT\((.+) elf64-x86-64\)$", re.M)
ENTRY = re.compile(
    r"^ (?P<section>\S+)\s+0x[0-9a-f]+ +0x(?P<size>[0-9a-f]+) (?P<file>\S.*)$"
    r"|^ \*fill\* +0x[0-9a-f]+ +0x(?P<fill>[0-9a-f]+) *$"
    r"|^ +0x[0-9a-f]+ +(?P<symbol>\S+)$",
    re.M,
)


@dataclass
class Section:
    name: str
    size: int
    file: str
    symbols: list


def linked_code(path):
    """Read the input sections that are in .text of the output, and the path of the output."""
    try:
        text = path.read_text(encoding="utf-8", errors="replace")
    except OSError as error:
        sys.exit(f"cannot read {path}: {error.strerror}")
    memory_map = text.partition(MEMORY_MAP)[2]
    code, output = TEXT.search(memory_map), OUTPUT.search(memory_map)
    if not code or not output:
        sys.exit(f"cannot read {path}: it is not a complete map of GNU ld")
    sections, filled = [], 0
    for entry in ENTRY.finditer(code[2]):
        if entry["section"]:
            sections.append(Section(entry["section"], int(entry["size"], 16), entry["file"], []))
        elif entry["fill"]:
            filled += int(entry["fill"], 16)
        elif sections:
            sections[-1].symbols.append(entry["symbol"])
    found, total = sum(section.size for section in sections) + filled, int(code[1], 16)
    if found != total:
        sys.exit(f"cannot read {path}: its .text has {total} bytes, but the sections in it have {found}")
    return [section for section in sections if section.size], Path(output[1])


def check_needed(path, sections):
    for symbol, file in NEEDED.items():
        if not any(symbol in section.symbols and file in section.file for section in sections):
            sys.exit(f"{path} does not show {symbol}, which is in every build")


def unconfirmed(section):
    names = {*section.symbols, section.name.rpartition(".")[2]}
    return sorted(names & DIVISION) or ([section.name] if CRATE in section.name + section.file else [])


def check(path, binary):
    sections, output = linked_code(path)
    check_needed(path, sections)
    if not output.is_file() or output.read_bytes() != binary.read_bytes():
        sys.exit(f"{path} is for another binary: {output}")
    found = sorted({name for section in sections for name in unconfirmed(section)})
    if found:
        sys.exit(f"the binary has {CRATE} code whose license is not confirmed: {', '.join(found)}")
    say(f"{path}: ok, {len(sections)} sections of code and none from {CRATE}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--map", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    args = parser.parse_args()
    check(args.map, args.binary)


if __name__ == "__main__":
    run_script(main)
