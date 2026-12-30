"""Make src/props.txt, the Unicode properties that regular expressions know, from the files of
the Unicode character database: python props.py FOLDER

Each line is `kind names|ranges`. Ranges are pairs of numbers in base 36: how far from the end of
the last one it starts, and how many more characters it has. Lines of strings have the characters
of each string instead."""
import os, re, sys

D = sys.argv[1]
DIG = "0123456789abcdefghijklmnopqrstuvwxyz"

def b36(n):
    s = ""
    while True:
        n, r = divmod(n, 36)
        s = DIG[r] + s
        if n == 0:
            return s

def lines(f):
    for l in open(os.path.join(D, f), encoding="utf-8"):
        l = l.split("#")[0].strip()
        if l:
            yield [x.strip() for x in l.split(";")]

def span(s):
    a, _, b = s.partition("..")
    return int(a, 16), int(b or a, 16)

def load(f, into):
    for l in lines(f):
        into.setdefault(l[1], []).append(span(l[0]))

def ranges(l):
    out, end = [], 0
    merged = []
    for a, b in sorted(l):
        if merged and a <= merged[-1][1] + 1:
            merged[-1][1] = max(b, merged[-1][1])
        else:
            merged.append([a, b])
    for a, b in merged:
        out.append(b36(a - end) + (" " + b36(b - a) if b > a else ""))
        end = b
    return ",".join(out)

BINARY = """ASCII_Hex_Digit Alphabetic Bidi_Control Bidi_Mirrored Case_Ignorable Cased
Changes_When_Casefolded Changes_When_Casemapped Changes_When_Lowercased Changes_When_NFKC_Casefolded
Changes_When_Titlecased Changes_When_Uppercased Dash Default_Ignorable_Code_Point Deprecated Diacritic
Emoji Emoji_Component Emoji_Modifier Emoji_Modifier_Base Emoji_Presentation Extended_Pictographic
Extender Grapheme_Base Grapheme_Extend Hex_Digit IDS_Binary_Operator IDS_Trinary_Operator ID_Continue
ID_Start Ideographic Join_Control Logical_Order_Exception Lowercase Math Noncharacter_Code_Point
Pattern_Syntax Pattern_White_Space Quotation_Mark Radical Regional_Indicator Sentence_Terminal
Soft_Dotted Terminal_Punctuation Unified_Ideograph Uppercase Variation_Selector White_Space
XID_Continue XID_Start""".split()

props = {}
for f in ["PropList", "DerivedCoreProperties", "DerivedBinaryProperties", "emoji-data", "DerivedNormalizationProps"]:
    load(f + ".txt", props)
short = {}
for l in lines("PropertyAliases.txt"):
    short[l[1]] = l[0]
out = []
for p in BINARY:
    names = [p] + ([short[p]] if short.get(p, p) != p else [])
    out.append("b %s|%s" % (" ".join(names), ranges(props[p])))

gc, sc = {}, {}
for l in lines("PropertyValueAliases.txt"):
    if l[0] == "gc":
        gc[l[1]] = l[1:]
    elif l[0] == "sc":
        sc[l[2]] = l[1:]
cats = {}
load("DerivedGeneralCategory.txt", cats)
for c, r in cats.items():
    out.append("g %s|%s" % (" ".join(dict.fromkeys(gc[c])), ranges(r)))
scripts = {}
load("Scripts.txt", scripts)
ext = {}
load("ScriptExtensions.txt", ext)
taken = [r for l in ext.values() for r in l]
chars = {c for a, b in taken for c in range(a, b + 1)}
more = {}
for names, l in ext.items():
    for n in names.split():
        more.setdefault(n, []).extend(l)
for s, r in sorted(scripts.items()):
    names = " ".join(dict.fromkeys(sc[s]))
    out.append("s %s|%s" % (names, ranges(r)))
    kept = [(c, c) for a, b in r for c in range(a, b + 1) if c not in chars] + more.get(sc[s][0], [])
    if ranges(kept) != ranges(r):
        out.append("x %s|%s" % (names, ranges(kept)))

seqs = {}
for f in ["emoji-sequences.txt", "emoji-zwj-sequences.txt"]:
    for l in lines(f):
        if ".." in l[0]:
            a, b = span(l[0])
            new = [[c] for c in range(a, b + 1)]
        else:
            new = [[int(x, 16) for x in l[0].split()]]
        seqs.setdefault(l[1], []).extend(new)
for n, l in seqs.items():
    out.append("e %s|%s" % (n, ",".join(" ".join(b36(c) for c in s) for s in l)))
open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../src/props.txt"), "w", encoding="utf-8", newline="\n").write("\n".join(out) + "\n")
