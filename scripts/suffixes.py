"""Make src/suffixes/list.bin anew: the names under which anyone can register one of their own.

    python scripts/suffixes.py              fetches the list
    python scripts/suffixes.py FILE         or reads it from a file

The list is the Public Suffix List of Mozilla and its volunteers, https://publicsuffix.org, which is under
the Mozilla Public License 2.0 (https://mozilla.org/MPL/2.0/); so is what is made of it here. Nothing is left
out but comments: the rules are written as a tree, from the last label to the first, and packed (raw DEFLATE).
`src/suffixes.rs` reads it. The first line names the version of the list, which can be had again at
https://github.com/publicsuffix/list by its commit.

The tree: names with commas between them; after each `*` if anyone can have whatever is under it, `!` if it is
an exception to that, `-` if it only leads to others; and in brackets those under it.
"""
import re
import sys
import urllib.request
import zlib
from pathlib import Path

FROM = "https://publicsuffix.org/list/public_suffix_list.dat"
TO = Path(__file__).resolve().parent.parent / "src" / "suffixes" / "list.bin"


def label(text):
    """As it stands in an address."""
    return text.lower() if text.isascii() else "xn--" + text.lower().encode("punycode").decode()


def tree(text):
    top = {}
    for line in text.splitlines():
        rule = line.split()[0] if line.strip() else ""
        if not rule or rule.startswith("//"):
            continue
        at = top
        for part in reversed(rule.lstrip("!").split(".")):
            at = at.setdefault(label(part), {})
        at[""] = "!" if rule.startswith("!") else "."
    return top


def written(node):
    out = []
    for name in sorted(k for k in node if k not in ("", "*")):
        kid = node[name]
        mark = {None: "-", ".": "", "!": "!"}[kid.get("")] + ("*" if "*" in kid else "")
        # Only whole names have been stood for by a star so far.
        assert set(kid.get("*", {})) <= {""} and re.fullmatch(r"[a-z0-9-]*[a-z0-9]", name), name
        inner = written(kid)
        out.append(name + mark + (f"({inner})" if inner else ""))
    return ",".join(out)


def main():
    if len(sys.argv) > 1:
        text = Path(sys.argv[1]).read_text(encoding="utf-8")
    else:
        text = urllib.request.urlopen(FROM, timeout=60).read().decode("utf-8")
    assert "===END ICANN DOMAINS===" in text and "===END PRIVATE DOMAINS===" in text, "that is not the whole list"
    about = [re.search(rf"^// {k}: (\S+)", text, re.M)[1] for k in ("VERSION", "COMMIT")]
    made = " ".join(about) + "\n" + written(tree(text))
    packer = zlib.compressobj(9, zlib.DEFLATED, -15, 9)
    packed = packer.compress(made.encode("ascii")) + packer.flush()
    TO.write_bytes(packed)
    print(f"{about[0]}: {len(text)} bytes, {len(made)} as a tree, {len(packed)} packed")


if __name__ == "__main__":
    main()
