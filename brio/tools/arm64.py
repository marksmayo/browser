#!/usr/bin/env python3
"""Write brio/src/jit/arm64.txt: the machine code that Brio makes for arm64, and what LLVM reads in it.

  python brio/tools/arm64.py [path to llvm-objdump]

Read what changed before committing it: the test only says that nothing changed.
"""
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OBJDUMP = sys.argv[1] if len(sys.argv) > 1 else "llvm-objdump"


def read(words, objdump, folder):
    """What LLVM says of each instruction, all of them lying one after the other."""
    raw, obj = folder / "code.bin", folder / "code.o"
    raw.write_bytes(b"".join(int(w, 16).to_bytes(4, "little") for w in words))
    subprocess.run([str(objdump).replace("objdump", "objcopy"), "-I", "binary", "-O", "elf64-littleaarch64", str(raw), str(obj)], check=True)
    text = subprocess.run([objdump, "-D", "--no-show-raw-insn", str(obj)], check=True, capture_output=True, text=True).stdout
    said = {int(m[1], 16): " ".join(m[2].split()) for m in re.finditer(r"^\s*([0-9a-f]+):\s+(.*)$", text, re.M)}
    return [said.get(4 * i, "?") for i in range(len(words))]


def main():
    with tempfile.TemporaryDirectory() as t:
        folder = Path(t)
        made = folder / "made.txt"
        subprocess.run(["cargo", "test", "-p", "brio", "--lib", "arm64_code"], check=True, cwd=ROOT, env={**os.environ, "ARM64_OUT": str(made)})
        lines = ["# Made by brio/tools/arm64.py. Jumps are to where the piece of code begins, or to 64 bytes from there."]
        for line in made.read_text(encoding="utf-8").split("\n"):
            what, words = line.rsplit("|", 1)
            lines.append(what)
            words = words.split()
            for w, says in zip(words, read(words, OBJDUMP, folder) if words else []):
                # The names LLVM makes up for places say nothing.
                lines.append(f"    {w} {re.sub(' <.*>', '', says)}")
    (ROOT / "src/jit/arm64.txt").write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
