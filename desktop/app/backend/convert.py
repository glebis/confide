"""Turn a document into Markdown, in memory, on this computer.

Supported: .docx (standard library only), .pdf (needs `pypdf`), .rtf, .txt, .md.
Old .doc files are not supported: the user is asked to save them as .docx.

Only text and the structure Markdown can carry is kept (headings, bold, italic,
lists, tables as rows). Comments, tracked deletions, hidden text, headers,
footers, document properties and images are left out. Images and scans are
reported as a warning because their text cannot be read.
"""
import os
import re
import zipfile
import xml.etree.ElementTree as ET

W = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"

SUPPORTED = (".docx", ".pdf", ".rtf", ".txt", ".md", ".markdown")


class ConvertError(Exception):
    """A message meant for the user (plain language)."""


def convert(path):
    """Return (markdown, warnings)."""
    ext = os.path.splitext(path)[1].lower()
    if ext == ".doc":
        raise ConvertError("Old Word files (.doc) are not supported. "
                           "Open it in Word and save it as .docx, then try again.")
    if ext not in SUPPORTED:
        raise ConvertError("This file type is not supported. "
                           "Use Word (.docx), PDF, RTF or a text file.")
    if ext == ".docx":
        return _docx(path)
    if ext == ".pdf":
        return _pdf(path)
    if ext == ".rtf":
        with open(path, "rb") as f:
            return _rtf(f.read().decode("latin-1")), []
    return _text(path), []


def _text(path):
    with open(path, "rb") as f:
        raw = f.read()
    # A UTF-16 byte order mark is the only reliable UTF-16 signal: without one,
    # an even-length cp1251 file decodes as valid garbage UTF-16, so we only try
    # UTF-16 when the BOM is present.
    if raw[:2] in (b"\xff\xfe", b"\xfe\xff"):
        try:
            return raw.decode("utf-16")
        except UnicodeDecodeError:
            pass
    for enc in ("utf-8-sig", "cp1251", "latin-1"):
        try:
            return raw.decode(enc)
        except UnicodeDecodeError:
            continue
    return raw.decode("utf-8", errors="replace")


# ------------------------------------------------------------------ docx

def _docx(path):
    try:
        z = zipfile.ZipFile(path)
    except zipfile.BadZipFile:
        raise ConvertError("This Word file could not be opened. It may be damaged or password-protected.")
    with z:
        try:
            root = ET.fromstring(z.read("word/document.xml"))
        except KeyError:
            raise ConvertError("This does not look like a Word document.")
        numbered = _numbered_ids(z)
        has_images = any(n.startswith("word/media/") for n in z.namelist())
    body = root.find(W + "body")
    out = []
    for el in body:
        if el.tag == W + "p":
            line = _para(el, numbered)
            if line is not None:
                out.append(line)
        elif el.tag == W + "tbl":
            out.extend(_table(el, numbered))
    md = "\n\n".join(part for part in out if part.strip())
    md = re.sub(r"\n{3,}", "\n\n", md).strip() + "\n"
    warnings = []
    if has_images:
        warnings.append("This file contains pictures. Text inside pictures can't be read or hidden.")
    return md, warnings


def _numbered_ids(z):
    """numIds whose first level is a decimal list (so we can print 1. vs -)."""
    try:
        root = ET.fromstring(z.read("word/numbering.xml"))
    except KeyError:
        return set()
    decimal_abs = set()
    for a in root.findall(W + "abstractNum"):
        lvl = a.find(W + "lvl")
        fmt = lvl.find(W + "numFmt") if lvl is not None else None
        if fmt is not None and fmt.get(W + "val") == "decimal":
            decimal_abs.add(a.get(W + "abstractNumId"))
    ids = set()
    for n in root.findall(W + "num"):
        a = n.find(W + "abstractNumId")
        if a is not None and a.get(W + "val") in decimal_abs:
            ids.add(n.get(W + "numId"))
    return ids


def _runs_text(p):
    parts = []
    for node in p.iter():
        if node.tag == W + "r":
            rpr = node.find(W + "rPr")
            if rpr is not None and rpr.find(W + "vanish") is not None:
                continue  # hidden text
            bold = rpr is not None and _on(rpr.find(W + "b"))
            ital = rpr is not None and _on(rpr.find(W + "i"))
            txt = ""
            for c in node:
                if c.tag == W + "t":
                    txt += c.text or ""
                elif c.tag == W + "tab":
                    txt += "\t"
                elif c.tag in (W + "br", W + "cr"):
                    txt += "\n"
            if not txt:
                continue
            if bold and txt.strip():
                txt = _wrap(txt, "**")
            elif ital and txt.strip():
                txt = _wrap(txt, "*")
            parts.append(txt)
    text = "".join(parts)
    return text.replace("****", "")


def _on(el):
    return el is not None and el.get(W + "val") not in ("0", "false")


def _wrap(txt, mark):
    lead = len(txt) - len(txt.lstrip())
    trail = len(txt) - len(txt.rstrip())
    core = txt.strip()
    return txt[:lead] + mark + core + mark + (txt[len(txt) - trail:] if trail else "")


def _para(p, numbered):
    # Deleted text (w:del) holds w:delText, which _runs_text ignores; inserted
    # text (w:ins) is kept as part of the document.
    text = _runs_text(p)
    if not text.strip():
        return ""
    ppr = p.find(W + "pPr")
    style = ""
    if ppr is not None:
        ps = ppr.find(W + "pStyle")
        style = (ps.get(W + "val") or "") if ps is not None else ""
        num = ppr.find(W + "numPr")
        if num is not None:
            ilvl = num.find(W + "ilvl")
            depth = int(ilvl.get(W + "val")) if ilvl is not None else 0
            nid = num.find(W + "numId")
            mark = "1." if nid is not None and nid.get(W + "val") in numbered else "-"
            return "  " * depth + f"{mark} {text.strip()}"
    m = re.match(r"(?i)heading\s*(\d)|title", style.replace("Heading", "heading "))
    if m:
        level = int(m.group(1)) if m.group(1) else 1
        return "#" * min(level, 6) + " " + text.replace("**", "").strip()
    return text.strip()


def _table(tbl, numbered):
    rows = []
    for tr in tbl.findall(W + "tr"):
        cells = []
        for tc in tr.findall(W + "tc"):
            cells.append(" ".join((_para(p, numbered) or "").replace("|", "/")
                                  for p in tc.findall(W + "p")).strip())
        rows.append("| " + " | ".join(cells) + " |")
    if rows:
        ncol = rows[0].count("|") - 1
        rows.insert(1, "|" + " --- |" * ncol)
    return ["\n".join(rows)]


# ------------------------------------------------------------------ pdf

def _pdf(path):
    try:
        from pypdf import PdfReader
    except ImportError:
        raise ConvertError("PDF support is not installed yet. Open Settings to add it.")
    try:
        reader = PdfReader(path)
    except Exception:
        raise ConvertError("This PDF could not be opened. It may be damaged or password-protected.")
    pages, empty = [], 0
    for page in reader.pages:
        t = (page.extract_text() or "").strip()
        if not t:
            empty += 1
        pages.append(t)
    warnings = []
    if empty:
        warnings.append(f"{empty} page(s) have no readable text, probably scans. "
                        "Their content was not checked.")
    md = "\n\n".join(p for p in pages if p)
    if not md.strip():
        raise ConvertError("This PDF has no readable text. It is probably a scan.")
    return md + "\n", warnings


# ------------------------------------------------------------------ rtf

_RTF_SKIP = ("fonttbl", "colortbl", "stylesheet", "info", "pict", "header", "footer",
             "headerl", "headerr", "footerl", "footerr", "*")


def _rtf(src):
    out, stack, skip = [], [], False
    i, n = 0, len(src)
    uc_skip, uc_n = 0, 1
    while i < n:
        ch = src[i]
        if ch == "{":
            stack.append(skip)
            i += 1
        elif ch == "}":
            skip = stack.pop() if stack else False
            i += 1
        elif ch == "\\":
            m = re.match(r"\\([a-zA-Z]+)(-?\d+)? ?|\\'([0-9a-fA-F]{2})|\\(.)", src[i:])
            if not m:
                i += 1
                continue
            i += m.end()
            word, arg, hexv, sym = m.group(1), m.group(2), m.group(3), m.group(4)
            if word:
                if word in _RTF_SKIP:
                    skip = True
                elif skip:
                    pass
                elif word in ("par", "line"):
                    out.append("\n")
                elif word == "tab":
                    out.append("\t")
                elif word == "uc" and arg:
                    uc_n = int(arg)
                elif word == "u" and arg:
                    code = int(arg)
                    out.append(chr(code + 65536 if code < 0 else code))
                    uc_skip = uc_n
            elif hexv and not skip:
                if uc_skip:
                    uc_skip -= 1
                else:
                    out.append(bytes([int(hexv, 16)]).decode("cp1252", errors="replace"))
            elif sym == "*":
                skip = True
            elif sym and not skip:
                out.append(sym)
        else:
            if uc_skip and ch not in "\r\n":
                uc_skip -= 1  # the plain-text fallback after \uN
            elif not skip and ch not in "\r\n":
                out.append(ch)
            i += 1
    text = "".join(out)
    # RTF writes characters outside the BMP (emoji) as two \u escapes that form a
    # UTF-16 surrogate pair. Left as-is they are lone surrogates that cannot be
    # encoded to UTF-8 (the engine serialises Markdown as JSON), so recombine the
    # pairs into real code points and replace any leftover lone surrogates.
    if any("\ud800" <= ch <= "\udfff" for ch in text):
        text = text.encode("utf-16", "surrogatepass").decode("utf-16", "replace")
    text = re.sub(r"[ \t]+\n", "\n", text)
    return re.sub(r"\n{3,}", "\n\n", text).strip() + "\n"
