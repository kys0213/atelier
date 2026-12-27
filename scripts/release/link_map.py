#!/usr/bin/env python3
"""Refuse a Linux binary with code whose license is not confirmed, by the GNU ld map of the build that made it."""
import argparse
import re
import sys
from dataclasses import dataclass
from pathlib import Path

from common import run_script, say

DIVISION = re.compile(r"__(?:u?div|u?mod|u?divmod)ti[34]|u128_div_rem")
CRATE = "compiler_builtins"
NEEDED = {"main": "atelier-", "__libc_start_main": "libc.a("}
MEMORY_MAP = "\nLinker script and memory map\n"
OUTPUT_SECTION = re.compile(
    r"^(?P<name>\S+)\s+0x(?P<address>[0-9a-f]+) +0x(?P<size>[0-9a-f]+).*\n(?P<body>(?: .*\n|\n)*)", re.M
)
OUTPUT = re.compile(r"^OUTPUT\((.+) elf64-x86-64\)$", re.M)
ENTRY = re.compile(
    r"^ (?P<section>\S+)\s+0x[0-9a-f]+ +0x(?P<size>[0-9a-f]+) (?P<file>\S.*)$"
    r"|^ \*fill\* +0x[0-9a-f]+ +0x(?P<fill>[0-9a-f]+) *$"
    r"|^ +0x[0-9a-f]+ +(?P<symbol>\S.*)$",
    re.M,
)


@dataclass
class Section:
    name: str
    size: int
    file: str
    symbols: list


def linked_code(path):
    """Read the input sections in .text of the output, those in its other loaded sections, and the path of the output."""
    try:
        text = path.read_text(encoding="utf-8", errors="replace")
    except OSError as error:
        sys.exit(f"cannot read {path}: {error.strerror}")
    memory_map = text.partition(MEMORY_MAP)[2]
    # GNU ld gives address 0 to the sections that are not loaded, such as .comment.
    loaded = [match for match in OUTPUT_SECTION.finditer(memory_map) if int(match["address"], 16)]
    code, output = next((match for match in loaded if match["name"] == ".text"), None), OUTPUT.search(memory_map)
    if not code or not output:
        sys.exit(f"cannot read {path}: it is not a complete map of GNU ld")
    sections, filled = input_sections(code["body"])
    found, total = sum(section.size for section in sections) + filled, int(code["size"], 16)
    if found != total:
        sys.exit(f"cannot read {path}: its .text has {total} bytes, but the sections in it have {found}")
    others = [section for match in loaded if match is not code for section in input_sections(match["body"])[0]]
    return [section for section in sections if section.size], [section for section in others if section.size], Path(output[1])


def input_sections(body):
    sections, filled = [], 0
    for entry in ENTRY.finditer(body):
        if entry["section"]:
            sections.append(Section(entry["section"], int(entry["size"], 16), entry["file"], []))
        elif entry["fill"]:
            filled += int(entry["fill"], 16)
        elif sections:
            sections[-1].symbols.append(entry["symbol"])
    return sections, filled


def check_needed(path, sections):
    for symbol, file in NEEDED.items():
        if not any(symbol in section.symbols and file in section.file for section in sections):
            sys.exit(f"{path} does not show {symbol}, which is in every build")


def division(section):
    return {match[0] for name in (section.name, *section.symbols) for match in DIVISION.finditer(name)}


def unconfirmed(section):
    return division(section) or ({section.name} if CRATE in section.name + section.file else set())


def check(path, binary):
    sections, others, output = linked_code(path)
    check_needed(path, sections)
    if not output.is_file() or output.read_bytes() != binary.read_bytes():
        sys.exit(f"{path} is for another binary: {output}")
    found = set().union(*map(unconfirmed, sections), *map(division, others))
    if found:
        sys.exit(f"the binary has 128-bit division or {CRATE} code whose license is not confirmed: {', '.join(sorted(found))}")
    say(f"{path}: ok, {len(sections)} sections of code and none from {CRATE}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--map", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    args = parser.parse_args()
    check(args.map, args.binary)


if __name__ == "__main__":
    run_script(main)
